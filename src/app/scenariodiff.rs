//! A scenario on another instance
//! in the seat: the verdict, which mark is which side, then its state, its
//! triggers and its steps side by side down to the field, its script line by
//! line, its other settings, and what was not compared. Everything is
//! computed in dss (`Server::scenario_diff`); this draws it.

use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, pos2, vec2};

use super::Task;
use super::highlight;
use super::kit;
use super::scenarios::{layout, paint};
use super::theme::{Palette, mono, sans};
use crate::dss::diff::DiffLine;
use crate::dss::scenariodiff::{FieldDiff, PartDiff, ScenarioDiff, ScriptDiff};
use crate::ui::Server;
use crate::ui::diff::Verdict;

/// `line-height: 1.45` at 12 px and 11 px, `1.55` in a code box.
const LINE: f32 = 12.0 * 1.45;
const LINE_2XS: f32 = 11.0 * 1.45;
const CODE: f32 = 12.0 * 1.55;
/// A folded run is its 11 px words' line.
const FOLD: f32 = 11.0 * 1.55;

pub struct Diff {
    pub instance: String,
    read: Option<Task<Result<Verdict<ScenarioDiff>, String>>>,
    got: Option<Result<Verdict<ScenarioDiff>, String>>,
    /// The rows folded, by `triggers:i` / `steps:i`.
    folded: HashSet<String>,
    /// How far each code box has scrolled sideways.
    side: HashMap<String, f32>,
}

impl Diff {
    /// The scenario on both sides.
    pub fn read(server: &Server, ctx: &egui::Context, here: &str, against: &str, project: &str, id: &str) -> Diff {
        let (s, h, t, p, i) = (server.clone(), here.to_string(), against.to_string(), project.to_string(), id.to_string());
        let read = Task::spawn(ctx, async move {
            let (a, b) = (s.client(&h).map_err(|e| format!("{e:#}"))?, s.client(&t).map_err(|e| format!("{e:#}"))?);
            s.scenario_diff(&a, &b, &p, &i).await.map_err(|(_, e)| e.said())
        });
        Diff { instance: against.into(), read: Some(read), got: None, folded: HashSet::new(), side: HashMap::new() }
    }

    /// Read, and not being read again.
    pub fn done(&self) -> bool {
        self.got.is_some()
    }

    /// The view from `top` in `w`; answers its height.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, p: &Palette, x: f32, top: f32, w: f32, body: Rect, id: &str) -> f32 {
        if let Some(got) = self.read.as_mut().and_then(|t| t.ready()) {
            self.got = Some(std::mem::replace(got, Err(String::new())));
            self.read = None;
        }
        let d = match &self.got {
            None => return paint(painter, pos2(x, top), w, &[(tr(format!("Reading {id} on {}…", self.instance), format!("Lecture de {id} sur {}…", self.instance)), sans(12.0, 400), p.text_faint)], 18.0),
            Some(Err(e)) => return paint(painter, pos2(x, top), w, &[(e.clone(), sans(12.0, 400), p.warn)], LINE),
            Some(Ok(v)) => v,
        };
        let mut y = top;
        let tone = if d.diff.identical { p.text_dim } else { p.warn };
        y += paint(painter, pos2(x, y), w, &[(d.summary.clone(), sans(12.0, 400), tone)], LINE);

        // Which side is which, once: every mark below is read against it.
        y += 7.0;
        let words = |t: &str| (t.to_string(), sans(11.0, 400), p.text_faint);
        let mark = |t: &str, c: Color32| (t.to_string(), mono(11.0, 400), c);
        let legend = [mark("+", p.ok), words(&format!(" {} · ", d.here)), mark("−", p.danger), words(&format!(" {} · ", d.there)), mark("~", p.warn), words(tr(" on both, different", " sur les deux, différent"))];
        y += paint(painter, pos2(x, y), w, &legend, LINE_2XS);

        let mut ctx = Ctx { ui, painter, p, x, w, body, folded: &mut self.folded, side: &mut self.side, here: &d.here, there: &d.there };
        let s = &d.diff;
        let on_off = |on: bool| if on { tr("active", "actif") } else { tr("inactive", "inactif") }.to_string();
        let mut state = vec![];
        if s.here_active != s.there_active {
            state.push(FieldDiff { kind: "~".into(), path: "active".into(), here: on_off(s.here_active), there: on_off(s.there_active), lines: vec![] });
        }
        if s.here_type != s.there_type {
            let or_q = |t: &str| if t.is_empty() { "?".to_string() } else { t.to_string() };
            state.push(FieldDiff { kind: "~".into(), path: "type".into(), here: or_q(&s.here_type), there: or_q(&s.there_type), lines: vec![] });
        }
        if !state.is_empty() {
            y += 13.0;
            y = ctx.section(y, tr("State", "État"), None, &[], |c, y| c.fields(y, &state, c.x, c.w, "state"));
        }

        y += 13.0;
        let trig: Vec<Part> = s.triggers.iter().enumerate().map(|(i, t)| Part::trigger(t, i)).collect();
        y = ctx.section(y, tr("When", "Quand"), Some(s.triggers.len()), &trig, |c, y| if trig.is_empty() { c.empty(y, tr("No trigger on either side.", "Aucun déclencheur d'un côté comme de l'autre.")) } else { c.parts(y, &trig) });

        if !s.steps.is_empty() || s.script.is_none() {
            y += 13.0;
            let steps: Vec<Part> = s.steps.iter().enumerate().map(|(i, t)| Part::step(t, i)).collect();
            y = ctx.section(y, tr("Steps", "Étapes"), Some(s.steps.len()), &steps, |c, y| if steps.is_empty() { c.empty(y, tr("No step on either side.", "Aucune étape d'un côté comme de l'autre.")) } else { c.parts(y, &steps) });
        }
        if let Some(sc) = &s.script {
            y += 13.0;
            y = ctx.section(y, "Script", None, &[], |c, y| c.script(y, sc));
        }
        if !s.settings.is_empty() {
            y += 13.0;
            y = ctx.section(y, tr("Settings", "Réglages"), Some(s.settings.len()), &[], |c, y| c.fields(y, &s.settings, c.x, c.w, "settings"));
        }
        // What "identiques" did not look at, said rather than implied.
        if !s.ignored.is_empty() {
            y += 13.0;
            y = ctx.empty(y, &tr(format!("Not compared: {} — the history each instance keeps of its own copy.", s.ignored.join(", ")), format!("Non comparé : {} — l'historique que chaque instance tient de sa propre copie.", s.ignored.join(", "))));
        }
        if !s.waived.is_empty() {
            y += 13.0;
            y = ctx.empty(y, &tr(format!("Left out in the settings: {} — the user the scenario runs as.", s.waived.join(", ")), format!("Écarté dans les réglages : {} — l'utilisateur sous lequel le scénario s'exécute.", s.waived.join(", "))));
        }
        y - top
    }
}

/// A trigger or a step of either side, in the words its row says it in.
struct Part<'a> {
    kind: &'a str,
    key: String,
    title: String,
    sub: String,
    /// `1`, or `2→3` when the step moved.
    num: String,
    fields: &'a [FieldDiff],
}

impl<'a> Part<'a> {
    fn trigger(t: &'a PartDiff<crate::dss::scenarios::TriggerView>, i: usize) -> Part<'a> {
        let v = t.here.as_ref().or(t.there.as_ref());
        let title = v.map_or(String::new(), |v| if v.summary.is_empty() { v.r#type.clone() } else { v.summary.clone() });
        let sub = if v.is_some_and(|v| !v.active) { tr("inactive", "inactif").into() } else { String::new() };
        Part { kind: &t.kind, key: format!("triggers:{i}"), title, sub, num: String::new(), fields: &t.fields }
    }

    fn step(s: &'a PartDiff<crate::dss::scenarios::StepView>, i: usize) -> Part<'a> {
        let v = s.here.as_ref().or(s.there.as_ref());
        let title = v.map_or(String::new(), |v| [&v.name, &v.summary, &v.r#type].into_iter().find(|t| !t.is_empty()).cloned().unwrap_or_default());
        let sub = v.map_or(String::new(), |v| {
            let parts = [if !v.summary.is_empty() && v.summary != v.name { v.summary.as_str() } else { "" }, if v.enabled { "" } else { tr("disabled", "désactivée") }];
            parts.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ")
        });
        let (a, b) = (s.here.as_ref().map_or(0, |v| v.index), s.there.as_ref().map_or(0, |v| v.index));
        let num = if a > 0 && b > 0 && a != b { format!("{a}→{b}") } else { a.max(b).to_string() };
        Part { kind: &s.kind, key: format!("steps:{i}"), title, sub, num, fields: &s.fields }
    }
}

struct Ctx<'a, 'u> {
    ui: &'u mut egui::Ui,
    painter: &'u egui::Painter,
    p: &'u Palette,
    x: f32,
    w: f32,
    body: Rect,
    folded: &'u mut HashSet<String>,
    side: &'u mut HashMap<String, f32>,
    here: &'a str,
    there: &'a str,
}

impl Ctx<'_, '_> {
    /// `section`: its head — the count, and Collapse all / Expand all when
    /// two rows or more fold — then its body. Answers where it ends.
    fn section(&mut self, y: f32, title: &str, count: Option<usize>, parts: &[Part], body: impl FnOnce(&mut Self, f32) -> f32) -> f32 {
        let (p, painter) = (self.p, self.painter);
        let foldable: Vec<&Part> = parts.iter().filter(|r| !r.fields.is_empty()).collect();
        let head_h = if foldable.len() >= 2 { 20.0 } else { LINE_2XS };
        super::scenarios::sec_head(painter, p, self.x, y + (head_h - LINE_2XS) / 2.0, title, count);
        if foldable.len() >= 2 {
            let open = foldable.iter().any(|r| !self.folded.contains(&r.key));
            let word = if open { tr("Collapse all", "Tout replier") } else { tr("Expand all", "Tout déplier") };
            let bw = kit::tiny_width(painter, p, word);
            let r = Rect::from_min_size(pos2(self.x + self.w - bw, y), vec2(bw, 20.0));
            if kit::tiny(self.ui, painter, p, r.intersect(self.body), self.ui.scope_id().with(("scen-fold-all", title)), word, false) {
                for r in &foldable {
                    if open {
                        self.folded.insert(r.key.clone());
                    } else {
                        self.folded.remove(&r.key);
                    }
                }
            }
        }
        body(self, y + head_h + 6.0)
    }

    /// What an empty section says.
    fn empty(&mut self, y: f32, text: &str) -> f32 {
        y + paint(self.painter, pos2(self.x, y), self.w, &[(text.into(), sans(12.0, 400), self.p.text_faint)], 18.0)
    }

    /// A row per part, 2 px apart.
    fn parts(&mut self, mut y: f32, parts: &[Part]) -> f32 {
        for (k, part) in parts.iter().enumerate() {
            if k > 0 {
                y += 2.0;
            }
            y = self.part(y, part);
        }
        y
    }

    /// The side's mark and rule, the number, what it does, where
    /// it lives, and the fields that differ under a head that folds them.
    fn part(&mut self, top: f32, r: &Part) -> f32 {
        let (p, painter) = (self.p, self.painter);
        let (x, w) = (self.x, self.w);
        let (rule, ink) = match r.kind {
            "+" => (p.ok, p.ok),
            "-" => (p.danger, p.danger),
            "~" => (p.warn, p.warn),
            _ => (Color32::TRANSPARENT, p.text_faint),
        };
        let bx = x + 2.0 + 6.0 + 8.0 + 8.0;
        let bw = w - (bx - x) - 6.0;
        let n = r.fields.len();
        let shut = self.folded.contains(&r.key);
        let tail_h = if n > 0 || !matches!(r.kind, " " | "~") { LINE_2XS + 2.0 } else { 0.0 };
        let head_h = LINE.max(tail_h);
        let mut y = top + 4.0 + head_h;
        let fields_h = if n > 0 { 6.0 + self.fields_height(r.fields, bw) } else { 0.0 };
        let open = kit::fade(self.ui, self.ui.scope_id().with(("scen-dpart-open", &r.key)), !shut);
        if !shut {
            y += fields_h;
        }
        let bottom = y + 4.0;
        let row = Rect::from_min_max(pos2(x, top), pos2(x + w, bottom));
        if rule != Color32::TRANSPARENT {
            let edge = Rect::from_min_max(row.min, pos2(x + 2.0, row.bottom()));
            painter.rect_filled(edge, egui::CornerRadius { nw: kit::RADIUS_SM as u8, sw: kit::RADIUS_SM as u8, ne: 0, se: 0 }, rule);
        }
        let baseline = top + 4.0 + line_baseline(painter);
        let mark = match r.kind {
            "-" => "−",
            " " => "",
            k => k,
        };
        at_baseline(painter, pos2(x + 8.0, baseline), mark, mono(12.0, 400), ink);

        // The head: the whole line is the toggle of a row that folds.
        let head = Rect::from_min_size(pos2(bx, top + 4.0), vec2(bw, head_h));
        let hover = if n > 0 {
            let resp = self.ui.interact(head.intersect(self.body), self.ui.scope_id().with(("scen-dtoggle", &r.key)), Sense::click());
            if resp.hovered() {
                self.ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                if shut {
                    self.folded.remove(&r.key);
                } else {
                    self.folded.insert(r.key.clone());
                }
            }
            resp.hovered()
        } else {
            false
        };
        // The chevron, turned a quarter while open, over `DUR`.
        if n > 0 {
            let c = pos2(bx + 4.0, head.center().y);
            let a = open * std::f32::consts::FRAC_PI_2;
            let rot = |q: Pos2| {
                let v = q - pos2(4.0, 4.0);
                c + vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos())
            };
            painter.add(egui::Shape::line(vec![rot(pos2(2.5, 1.5)), rot(pos2(5.5, 4.0)), rot(pos2(2.5, 6.5))], Stroke::new(1.3, p.text_faint)));
        }
        let same = r.kind == " ";
        let mut hx = bx + 8.0 + 6.0;
        let right = bx + bw;
        // The side and the count sit at the right; the words keep what is left.
        let mut tail = vec![];
        if n > 0 {
            tail.push((format!("{n} {}{}", tr("field", "champ"), if n > 1 { "s" } else { "" }), p.text_faint));
        }
        match r.kind {
            "+" => tail.insert(0, (format!("{} {}", tr("only on", "seulement sur"), self.here), p.ok)),
            "-" => tail.insert(0, (format!("{} {}", tr("only on", "seulement sur"), self.there), p.danger)),
            _ => {}
        }
        let mut tx = right;
        for (t, c) in tail.iter().rev() {
            let g = painter.layout_no_wrap(t.clone(), sans(11.0, 400), *c);
            tx -= g.size().x;
            at_baseline(painter, pos2(tx, baseline), t, sans(11.0, 400), *c);
            tx -= 6.0;
        }
        if !r.num.is_empty() {
            hx = at_baseline(painter, pos2(hx, baseline), &r.num, mono(10.0, 500), p.text_dim) + 6.0;
        }
        let (aw, ac) = if same { (400, p.text_dim) } else { (500, if hover { kit::accent_hover(p) } else { p.text }) };
        hx = at_baseline(painter, pos2(hx, baseline), &clip(painter, &r.title, sans(12.0, aw), tx - hx), sans(12.0, aw), ac) + 6.0;
        if !r.sub.is_empty() && hx < tx {
            at_baseline(painter, pos2(hx, baseline), &clip(painter, &r.sub, sans(12.0, 400), tx - hx), sans(12.0, 400), p.text_faint);
        }
        if n > 0 && !shut {
            self.fields(top + 4.0 + head_h + 6.0, r.fields, bx, bw, &r.key);
        }
        bottom
    }

    fn fields_height(&self, fields: &[FieldDiff], w: f32) -> f32 {
        fields.iter().enumerate().map(|(k, f)| if k > 0 { 8.0 } else { 0.0 } + self.path_h(f, w) + 3.0 + code_h(f)).sum()
    }

    fn path_h(&self, f: &FieldDiff, w: f32) -> f32 {
        layout(self.painter, w, &[(f.path.clone(), mono(10.5, 400), self.p.text_dim)], 14.0).size().y
    }

    /// Each field under its path, 8 px apart.
    fn fields(&mut self, mut y: f32, fields: &[FieldDiff], x: f32, w: f32, of: &str) -> f32 {
        for (k, f) in fields.iter().enumerate() {
            if k > 0 {
                y += 8.0;
            }
            y += paint(self.painter, pos2(x, y), w, &[(f.path.clone(), mono(10.5, 400), self.p.text_dim)], 14.0) + 3.0;
            let lang = language(&f.path);
            let key = format!("{of}/{k}");
            y = if f.lines.is_empty() {
                let mut rows = vec![];
                if f.kind != "-" {
                    rows.push(Row { kind: "+", text: &f.here, here: 0, there: 0 });
                }
                if f.kind != "+" {
                    rows.push(Row { kind: "-", text: &f.there, here: 0, there: 0 });
                }
                self.code(y, x, w, &rows, lang, false, &key)
            } else {
                self.code(y, x, w, &rows_of(&f.lines), lang, true, &key)
            };
        }
        y
    }

    /// What stopped the comparison, the same script, too
    /// long, or its lines.
    fn script(&mut self, y: f32, s: &ScriptDiff) -> f32 {
        let say = |c: &mut Self, text: &str, warn: bool| {
            let (ink, line) = if warn { (c.p.warn, LINE) } else { (c.p.text_faint, 18.0) };
            y + paint(c.painter, pos2(c.x, y), c.w, &[(text.into(), sans(12.0, 400), ink)], line)
        };
        if !s.note.is_empty() {
            return say(self, &s.note, true);
        }
        if s.identical {
            return say(self, tr("The same script on both sides, line for line.", "Le même script des deux côtés, ligne pour ligne."), false);
        }
        if s.too_long {
            return say(self, tr("The two scripts differ, but are too long to be compared line by line.", "Les deux scripts diffèrent, mais sont trop longs pour être comparés ligne à ligne."), true);
        }
        let (x, w) = (self.x, self.w);
        self.code(y, x, w, &rows_of(&s.lines), "python", true, "script")
    }

    /// The comparison's rows in a box of their own, which
    /// scrolls sideways without taking the panel along. Answers its bottom.
    #[allow(clippy::too_many_arguments)]
    fn code(&mut self, top: f32, x: f32, w: f32, rows: &[Row], lang: &str, numbered: bool, key: &str) -> f32 {
        let (p, painter) = (self.p, self.painter);
        let h = 2.0 + 8.0 + rows.iter().map(|r| if r.kind == "@" { FOLD } else { CODE }).sum::<f32>();
        let boxed = Rect::from_min_size(pos2(x, top), vec2(w, h));
        painter.rect_filled(boxed, kit::RADIUS_SM, p.bg_panel);
        painter.rect_stroke(boxed, kit::RADIUS_SM, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let inner = boxed.shrink(1.0);
        let cw = painter.layout_no_wrap("0".into(), mono(12.0, 400), p.text).size().x;
        // The gutter: as many digits as the largest number, on both sides.
        let digits = rows.iter().map(|r| r.here.max(r.there)).max().unwrap_or(1).max(1).to_string().len() as f32;
        let gut = |c: f32| if numbered { 2.0 * (digits * c + 8.0) } else { 0.0 };
        let code_x = |fold: bool| inner.left() + 14.0 + gut(if fold { painter.layout_no_wrap("0".into(), mono(13.0, 400), p.text).size().x } else { cw }) + 8.0 + 14.0;
        let widest = rows.iter().map(|r| r.text.chars().count() as f32 * cw).fold(0.0, f32::max) + code_x(false) - inner.left() + 14.0;
        let sx = self.side.entry(key.to_string()).or_default();
        let shown = inner.intersect(self.body);
        if self.ui.rect_contains_pointer(shown) {
            *sx -= self.ui.input(|i| i.smooth_scroll_delta.x);
        }
        *sx = sx.clamp(0.0, (widest - inner.width()).max(0.0));
        let sx = *sx;
        let clip = painter.with_clip_rect(painter.clip_rect().intersect(inner));
        let mut y = inner.top() + 4.0;
        for r in rows {
            let fold = r.kind == "@";
            let rh = if fold { FOLD } else { CODE };
            let line = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), rh));
            y += rh;
            let (tint, mark) = match r.kind {
                "+" => (Some(p.ok.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.ok),
                "-" => (Some(p.danger.gamma_multiply(if p.dark { 0.22 } else { 0.13 })), p.danger),
                _ => (None, p.text_faint),
            };
            if let Some(t) = tint {
                clip.rect_filled(line, 0.0, t);
            }
            let mid = line.center().y;
            let cx = code_x(fold);
            let code = clip.with_clip_rect(clip.clip_rect().intersect(Rect::from_min_max(pos2(cx, inner.top()), inner.max)));
            if fold {
                let mut job = egui::text::LayoutJob::single_section(r.text.to_string(), egui::TextFormat { font_id: sans(11.0, 400), color: p.text_faint, italics: true, ..Default::default() });
                job.wrap.max_width = f32::INFINITY;
                let g = code.layout_job(job);
                code.galley(pos2(cx - sx, mid - g.size().y / 2.0), g, p.text_faint);
                continue;
            }
            let x0 = inner.left() + 14.0;
            if numbered {
                let num = |n: usize, right: f32, c: Color32| {
                    if n > 0 {
                        clip.text(pos2(right, mid), Align2::RIGHT_CENTER, n.to_string(), mono(12.0, 400), c);
                    }
                };
                num(r.here, x0 + digits * cw, if r.kind == "+" { kit::mix(p.text_faint, p.ok, 0.7) } else { p.text_faint });
                num(r.there, x0 + 2.0 * digits * cw + 8.0, if r.kind == "-" { kit::mix(p.text_faint, p.danger, 0.7) } else { p.text_faint });
            }
            let mark_x = x0 + gut(cw);
            clip.text(pos2(mark_x, mid), Align2::LEFT_CENTER, if r.kind == "-" { "−" } else { r.kind.trim() }, mono(12.0, 400), mark);
            let mut job = egui::text::LayoutJob::default();
            if lang.is_empty() {
                job.append(r.text, 0.0, egui::TextFormat { font_id: mono(12.0, 400), color: p.text, ..Default::default() });
            } else {
                for t in highlight::tokens(r.text, lang) {
                    let class = if matches!(t.class, highlight::Class::Bracket(_)) { highlight::Class::Plain } else { t.class };
                    super::code::append_token(&mut job, &r.text[t.start..t.end], class, p, 12.0);
                }
            }
            let g = code.layout_job(job);
            code.galley(pos2(cx - sx, mid - g.size().y / 2.0), g, p.text);
        }
        boxed.bottom()
    }
}

/// One row of a code box: a mark, the text, both sides' numbers.
struct Row<'a> {
    kind: &'a str,
    text: &'a str,
    here: usize,
    there: usize,
}

fn rows_of(lines: &[DiffLine]) -> Vec<Row<'_>> {
    lines.iter().map(|l| Row { kind: &l.kind, text: &l.text, here: l.here, there: l.there }).collect()
}

fn code_h(f: &FieldDiff) -> f32 {
    let rows: f32 = if f.lines.is_empty() {
        (f.kind != "-") as u8 as f32 * CODE + (f.kind != "+") as u8 as f32 * CODE
    } else {
        f.lines.iter().map(|l| if l.kind == "@" { FOLD } else { CODE }).sum()
    };
    2.0 + 8.0 + rows
}

/// A path ending in the name of a query or a script is
/// coloured as one; anything else is a value.
fn language(path: &str) -> &'static str {
    let leaf = path.rsplit('.').next().unwrap_or("").to_lowercase();
    if leaf.contains("sql") {
        "sql_query"
    } else if leaf == "script" || leaf == "code" {
        "python"
    } else {
        ""
    }
}

/// Words cut to `room` with an ellipsis.
fn clip(painter: &egui::Painter, text: &str, font: FontId, room: f32) -> String {
    super::canvas::truncate(text, room.max(0.0), |t| painter.layout_no_wrap(t.into(), font.clone(), Color32::WHITE).size().x)
}

/// Text placed by its baseline, as a flex row aligns it; answers its right.
fn at_baseline(painter: &egui::Painter, at: Pos2, text: &str, font: FontId, color: Color32) -> f32 {
    if text.is_empty() {
        return at.x;
    }
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font.clone(), color, extra_letter_spacing: -0.006 * font.size, ..Default::default() });
    let g = painter.layout_job(job);
    let ascent = g.rows.first().and_then(|r| r.glyphs.first()).map_or(g.size().y * 0.8, |gl| gl.pos.y);
    let right = at.x + g.size().x;
    painter.galley(pos2(at.x, at.y - ascent), g, color);
    right
}

/// Where a 12 px line's baseline sits in its 1.45 line.
fn line_baseline(painter: &egui::Painter) -> f32 {
    let g = layout(painter, f32::INFINITY, &[("x".into(), sans(12.0, 400), Color32::WHITE)], LINE);
    g.rows.first().and_then(|r| r.glyphs.first()).map_or(LINE * 0.75, |gl| gl.pos.y)
}
