//! The palette (Ctrl+K), as palette.js and app.css's `.palette` have it: one
//! field over every kind of thing — commands, datasets, recipes, columns,
//! projects — narrowed by a sigil or the row of kinds, ranked by fuzzy.js,
//! and a pinned last line that lights everything that answers.

use crate::i18n::tr;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, epaint::ClippedShape, pos2, vec2};

use super::fuzzy::{self, Tier};
use super::kit;
use super::motion::{self, Look};
use super::theme::{Palette as Colors, mono, sans};

/// `KINDS`: sigil, label, what to say when nothing answers — each in
/// English and in French.
pub const KINDS: [(&str, &str, [&str; 2], [&str; 2]); 7] = [
    ("command", ">", ["Commands", "Commandes"], ["No command matches", "Aucune commande ne correspond"]),
    ("dataset", "@", ["Datasets", "Datasets"], ["No dataset matches", "Aucun dataset ne correspond"]),
    ("recipe", "!", ["Scripts", "Scripts"], ["No script matches", "Aucun script ne correspond"]),
    ("column", ":", ["Columns", "Colonnes"], ["No column matches", "Aucune colonne ne correspond"]),
    ("project", "#", ["Projects", "Projets"], ["No project matches", "Aucun projet ne correspond"]),
    ("scenario", "*", ["Scenarios", "Scénarios"], ["No scenario matches", "Aucun scénario ne correspond"]),
    ("code", "$", ["Code", "Code"], ["No script contains that", "Aucun script ne contient ça"]),
];

/// One of the `KINDS` pairs in the interface language.
fn said([en, fr]: [&'static str; 2]) -> &'static str {
    tr(en, fr)
}

/// One line the palette may offer, and what choosing it does.
pub struct Entry<A> {
    pub kind: &'static str,
    pub label: String,
    pub sub: String,
    pub hint: &'static str,
    pub weight: f32,
    pub pinned: bool,
    pub action: A,
}

/// What the entries say when there are none to list: a notice instead.
pub enum Source<A> {
    Entries(Vec<Entry<A>>),
    Notice(String),
}

#[derive(Default)]
pub struct PaletteState {
    pub open: bool,
    input: String,
    index: usize,
    /// The field is to be given the focus, its text selected from `select`.
    focus: bool,
    /// The search island it opens out of, where the bar drew it this frame;
    /// `None` where the bar has none (the home screen).
    pub from: Option<Rect>,
    /// When it opened, its scrim fading in from then.
    since: f64,
    /// `morphPop` in flight: opening or folding back, since when.
    pop: Option<(bool, f64)>,
    /// `kit::settle` of the opening.
    settle: u8,
    /// When it was put away: its scrim fades out after it (`fadeScrim`).
    gone: Option<f64>,
    /// Put away by a choice: its last picture, fading out over --dur as the
    /// page's `morph` fades the picture it took with the palette in it.
    leaving: Vec<ClippedShape>,
    /// `.palette-inner` as last drawn, for the tour.
    pub rect: Option<Rect>,
}

impl PaletteState {
    pub fn open(&mut self, prefill: &str, now: f64) {
        self.open = true;
        self.input = prefill.to_string();
        self.index = 0;
        self.focus = true;
        self.since = now;
        self.pop = Some((true, now));
        self.settle = kit::SETTLE;
        self.gone = None;
    }

    /// `closePalette`: folded back into the search island, or, once a
    /// choice is made, gone at once; the scrim fades out either way.
    pub fn close(&mut self, now: f64, fold: bool) {
        self.open = false;
        self.gone = Some(now);
        self.pop = fold.then_some((false, now));
    }

    /// Whether there is anything to draw: open, folding, or its scrim fading.
    pub fn shown(&self) -> bool {
        self.open || self.pop.is_some() || self.gone.is_some() || !self.leaving.is_empty()
    }

    /// Whether the bar leaves the search island to the palette
    /// (`.pop-open`): while it is open and while it folds back.
    /// Read at `now`, the time of the frame: the bar is drawn before the
    /// palette, which on the frame its fold ends draws no island, so the
    /// bar has to know that it ends then — or the island blinks out.
    pub fn island_hidden(&self, now: f64) -> bool {
        self.open || (self.from.is_some() && self.pop.is_some_and(|(_, since)| ((now - since) as f32) < kit::DUR_MORPH))
    }

    /// The kind narrowed to, and the query, lower case (`parse`).
    pub fn query(&self) -> (Option<&'static str>, String) {
        let text = self.input.trim();
        match KINDS.iter().find(|k| text.starts_with(k.1)) {
            Some(k) => (Some(k.0), text[k.1.len()..].trim().to_lowercase()),
            None => (None, text.to_lowercase()),
        }
    }

    fn set_kind(&mut self, kind: Option<&'static str>) {
        let (_, q) = self.query();
        self.input = match KINDS.iter().find(|k| Some(k.0) == kind) {
            Some(k) => format!("{}{q}", k.1),
            None => q,
        };
        self.index = 0;
        self.focus = true;
    }

    /// Draws the palette over `full`; answers the action chosen.
    pub fn ui<A: Clone>(&mut self, ui: &mut egui::Ui, p: &Colors, full: Rect, source: Source<A>) -> Option<A> {
        let now = ui.input(|i| i.time);
        let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("palette"));
        if let Some(at) = self.gone {
            // `morph()` fades it; under reduced motion it is gone at once.
            let a = if kit::still() { 0.0 } else { 1.0 - kit::progress(ui, now, at, 0.0, kit::DUR, kit::ease) };
            let mut painter = ui.ctx().layer_painter(layer);
            painter.rect_filled(full, 0.0, kit::scrim(p).gamma_multiply(a));
            painter.multiply_opacity(a);
            for c in &self.leaving {
                painter.with_clip_rect(c.clip_rect).add(c.shape.clone());
            }
            if a <= 0.0 {
                self.gone = None;
                self.leaving = Vec::new();
            }
        }
        if kit::settle(&mut self.settle) {
            self.since = now - 1.0 / 60.0;
            if let Some((true, since)) = &mut self.pop {
                *since = now - 1.0 / 60.0;
            }
        }
        let t = self.pop.map(|(o, since)| (o, (now - since) as f32));
        if t.is_some_and(|(o, t)| t >= kit::DUR_MORPH || (!o && self.from.is_none())) {
            self.pop = None;
        }
        if !self.open && self.pop.is_none() {
            return None;
        }
        let (kind, q) = self.query();
        // `render`: ranked, the best first, grouped by kind in the order the
        // kinds first appear.
        let (rows, pinned, notice) = match source {
            Source::Notice(n) => (vec![], None, Some(n)),
            Source::Entries(entries) => {
                let mut pinned = None;
                let mut rows: Vec<(Entry<A>, f32, Option<(usize, usize)>, Option<(usize, usize)>)> = vec![];
                for e in entries {
                    if e.pinned {
                        pinned = Some(e);
                        continue;
                    }
                    if kind.is_some_and(|k| k != e.kind) {
                        continue;
                    }
                    // The code search matched inside a recipe's source, which
                    // is not on the row: its rows keep the server's order, in
                    // their weight, rather than being scored on a string they
                    // were never searched by.
                    if e.kind == "code" {
                        let w = e.weight;
                        rows.push((e, w, None, None));
                        continue;
                    }
                    let on_label = fuzzy::matches(&e.label, &q);
                    let on_sub = if e.sub.is_empty() { fuzzy::NONE } else { fuzzy::matches(&e.sub, &q) };
                    let rank = on_label.score.max(on_sub.score * 0.6) * e.weight;
                    if rank > 0.0 {
                        let ls = (on_label.score > 0.0).then_some(on_label.span).flatten();
                        let ss = (on_sub.score > 0.0).then_some(on_sub.span).flatten();
                        rows.push((e, rank, ls, ss));
                    }
                }
                rows.sort_by(|a, b| b.1.total_cmp(&a.1));
                rows.truncate(200);
                let mut order: Vec<&str> = vec![];
                for r in &rows {
                    if !order.contains(&r.0.kind) {
                        order.push(r.0.kind);
                    }
                }
                rows.sort_by_key(|r| order.iter().position(|k| *k == r.0.kind));
                let notice = rows.is_empty().then(|| KINDS.iter().find(|k| Some(k.0) == kind).map_or(tr("Nothing matches", "Rien ne correspond"), |k| said(k.3)).to_string());
                (rows, pinned, notice)
            }
        };
        if self.index >= rows.len().max(1) {
            self.index = 0;
        }

        // The keys, before the field takes them; none once it is put away.
        let open = self.open;
        let (down, up, tab, back_tab, enter, shift_enter, esc) = ui.input_mut(|i| {
            if !open {
                return Default::default();
            }
            // With Maj first: a key asked for without it is taken with it too.
            let back_tab = i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab);
            let shift_enter = i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter);
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
                back_tab,
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                shift_enter,
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if esc {
            self.close(now, true);
            return None;
        }
        if !rows.is_empty() {
            if down {
                self.index = (self.index + 1) % rows.len();
            }
            if up {
                self.index = (self.index + rows.len() - 1) % rows.len();
            }
        }
        if tab || back_tab {
            let all: Vec<Option<&'static str>> = std::iter::once(None).chain(KINDS.iter().map(|k| Some(k.0))).collect();
            let at = all.iter().position(|k| *k == kind).unwrap_or(0);
            let next = if tab { (at + 1) % all.len() } else { (at + all.len() - 1) % all.len() };
            self.set_kind(all[next]);
        }
        // Painted all the same on the frame of a choice: its picture is
        // what fades out.
        let mut chosen = None;
        if enter && let Some(r) = rows.get(self.index) {
            chosen = Some(r.0.action.clone());
        }
        if shift_enter && let Some(e) = &pinned {
            chosen = Some(e.action.clone());
        }

        let mut painter = ui.ctx().layer_painter(layer);
        // `.palette`: the scrim fading in over --dur, and the box 14 vh down.
        if self.open {
            painter.rect_filled(full, 0.0, kit::scrim(p).gamma_multiply(kit::progress(ui, now, self.since, 0.0, kit::DUR, kit::ease)));
        }
        let start = ui.ctx().graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));

        // `fitToKinds`: as wide as the row of kinds needs, 560 at least.
        let seg_font = sans(12.0, 500);
        let measure = painter.clone();
        let tw = |t: &str, f: &egui::FontId| measure.layout_no_wrap(t.to_string(), f.clone(), p.text).size().x;
        // `.palette-sigil`: 14 px at least, border included, as Chrome lays it out.
        let sigil_w = |s: &str| (3.0 + tw(s, &mono(11.0, 400)) + 3.0).max(14.5);
        let mut seg_widths = vec![7.0 + tw(tr("All", "Tout"), &seg_font) + 7.0];
        seg_widths.extend(KINDS.iter().map(|k| 7.0 + sigil_w(k.1) + 4.0 + tw(said(k.2), &seg_font) + 7.0));
        // The row's own width: its buttons, 2 apart, in 2 of padding and a border.
        let kinds_w = 3.0 + seg_widths.iter().sum::<f32>() + 2.0 * (seg_widths.len() - 1) as f32 + 3.0;
        let w = (kinds_w + 26.0 + seg_widths.len() as f32).max(560.0).min(full.width() - 32.0);
        let top = full.top() + full.height() * 0.14;
        let max_h = full.height() * 0.62;

        let list_rows: f32 = {
            let mut h = 0.0;
            let mut group = "";
            for (e, ..) in &rows {
                if e.kind != group {
                    h += if group.is_empty() { 27.0 } else { GROUP_H };
                    group = e.kind;
                }
                h += row_h(e.kind);
            }
            if rows.is_empty() { 18.0 * 2.0 + 18.9 } else { h }
        };
        let foot_h = if pinned.is_some() { 1.0 + 8.0 + 18.9 + 8.0 } else { 0.0 };
        let head_h = 1.0 + 42.0 + 8.0 + 28.0 + 3.0;
        let h = (head_h + 5.0 + list_rows + 5.0 + foot_h + 1.0).min(max_h);
        let mut inner = Rect::from_min_size(pos2(full.center().x - w / 2.0, top), vec2(w, h));
        let mut child = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(inner));
        // Out of the search island and back into it, the box carrying the
        // shape and the two pictures trading places in it, each pinned to
        // its top left; without an island, `.palette-inner`'s own `rise`.
        let ctx = ui.ctx().clone();
        let pic = match (t, self.from) {
            (Some((opening, t)), Some(from)) => {
                ctx.request_repaint();
                let (boxed, island_a, panel_a) = motion::pop(opening, t, from, inner);
                kit::surface(&painter, boxed, kit::RADIUS_LG, p);
                painter.rect_stroke(boxed, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
                if island_a > 0.0 {
                    let island = motion::painted(&ctx, layer, Look { opacity: island_a, blur: motion::pop_blur(!opening, true, island_a), ..motion::STILL }, boxed);
                    let mut pic = child.new_child(egui::UiBuilder::new().max_rect(from));
                    pic.set_clip_rect(boxed);
                    pic.multiply_opacity(island.fade());
                    super::search(&mut pic, p, from);
                    island.end(&ctx);
                }
                inner = Rect::from_min_size(boxed.min, inner.size());
                let pic = motion::painted(&ctx, layer, Look { opacity: panel_a, blur: motion::pop_blur(!opening, false, panel_a), ..motion::STILL }, boxed.shrink(1.0));
                painter = painter.with_clip_rect(boxed.shrink(1.0));
                painter.multiply_opacity(pic.fade());
                child.set_clip_rect(boxed.shrink(1.0));
                child.multiply_opacity(pic.fade());
                Some(pic)
            }
            (Some((_, t)), None) => {
                let rise = kit::ease_morph(t / kit::DUR_MORPH);
                ctx.request_repaint();
                inner = inner.translate(vec2(0.0, -10.0 * (1.0 - rise)));
                let pic = motion::painted(&ctx, layer, Look { opacity: rise, blur: motion::into(rise), ..motion::STILL }, full);
                painter.multiply_opacity(pic.fade());
                child.multiply_opacity(pic.fade());
                Some(pic)
            }
            _ => None,
        };
        self.rect = Some(inner);
        let bg = ui.interact(full, ui.scope_id().with("palette-scrim"), Sense::click());
        if self.open && bg.clicked() && !inner.contains(bg.interact_pointer_pos().unwrap_or_default()) {
            self.close(now, true);
        }
        let _ = ui.interact(inner, ui.scope_id().with("palette-box"), Sense::click());
        kit::lift_lg(&painter, p, inner);
        painter.rect(inner, kit::RADIUS_LG, p.bg_elevated, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);

        // `.palette-input`.
        let field = Rect::from_min_size(inner.min + vec2(1.0, 1.0), vec2(w - 2.0, 42.0));
        // Its border-bottom is the field's last pixel row, inside its 42 px.
        painter.hline(inner.x_range(), field.bottom() - 0.5, Stroke::new(1.0, p.border));
        let id = ui.make_persistent_id("palette-input");
        let cased = kit::case_keys(ui, id, &mut self.input);
        let edit = egui::TextEdit::singleline(&mut self.input)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(sans(14.0, 400))
            .text_color(p.text)
            .hint_text(egui::RichText::new(tr("A dataset, a script, a column, a project, a scenario, a command…", "Un dataset, un script, une colonne, un projet, un scénario, une commande…")).font(sans(14.0, 400)).color(p.text_faint))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(field.width() - 28.0);
        let mut resp = child.put(field.shrink2(vec2(14.0, 0.0)), edit);
        if cased {
            resp.mark_changed();
        }
        if resp.changed() {
            self.index = 0;
        }
        if self.focus {
            resp.request_focus();
            self.focus = false;
        }

        // `.palette-kinds`: Tout, then each kind with its sigil.
        // Stretched to the box, 12 px in from each side.
        let seg = Rect::from_min_size(pos2(inner.left() + 12.0, field.bottom() + 8.0), vec2(w - 26.0, 28.0));
        painter.rect(seg, kit::RADIUS, p.bg_elevated, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let mut x = seg.left() + 3.0;
        for (k, bw) in seg_widths.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, seg.center().y - 11.0), vec2(*bw, 22.0));
            let this = if k == 0 { None } else { Some(KINDS[k - 1].0) };
            let on = this == kind;
            let b = child.interact(r, ui.scope_id().with(("palette-kind", k)), Sense::click());
            // `.seg-btn`: its hover over --dur.
            let h = kit::hover(ui, &b);
            let (fill, color) = if on { (p.accent_soft, p.accent) } else { (p.bg_hover.gamma_multiply(h), kit::mix(p.text_dim, p.text, h)) };
            painter.rect_filled(r, kit::RADIUS - 3.0, fill);
            let mut tx = r.left() + 7.0;
            if k > 0 {
                let s = KINDS[k - 1].1;
                let sw = sigil_w(s);
                let sr = Rect::from_min_size(pos2(tx, r.center().y - 7.0), vec2(sw, 14.0));
                painter.rect(sr, 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                painter.text(sr.center(), Align2::CENTER_CENTER, s, mono(11.0, 400), p.text_faint);
                tx += sw + 4.0;
            }
            painter.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, if k == 0 { tr("All", "Tout") } else { said(KINDS[k - 1].2) }, seg_font.clone(), color);
            if b.clicked() {
                self.set_kind(this);
            }
            x += bw + 2.0;
        }

        // `.palette-list`.
        let list = Rect::from_min_max(pos2(inner.left() + 1.0, seg.bottom() + 3.0), pos2(inner.right() - 1.0, inner.bottom() - 1.0 - foot_h));
        let clip = painter.with_clip_rect(list);
        if let Some(n) = &notice {
            clip.text(pos2(list.center().x, list.top() + 5.0 + 18.0 + 9.5), Align2::CENTER_CENTER, n, sans(13.0, 400), p.text_faint);
        }
        let mut y = list.top() + 5.0;
        let mut group = "";
        for (i, (e, _, ls, ss)) in rows.iter().enumerate() {
            if y > list.bottom() {
                break;
            }
            if e.kind != group {
                let first = group.is_empty();
                group = e.kind;
                let label = KINDS.iter().find(|k| k.0 == e.kind).map_or("", |k| said(k.2)).to_uppercase();
                let gy = y + if first { 4.0 } else { 9.0 };
                let mut job = egui::text::LayoutJob::default();
                job.append(&label, 0.0, egui::TextFormat { font_id: sans(11.0, 550), color: p.text_faint, extra_letter_spacing: 0.33, ..Default::default() });
                clip.galley(pos2(list.left() + 4.0 + 12.0, gy), clip.layout_job(job), p.text_faint);
                y += if first { 27.0 } else { GROUP_H };
            }
            let r = Rect::from_min_size(pos2(list.left() + 5.0, y), vec2(list.width() - 10.0, row_h(e.kind)));
            let resp = child.interact(r.intersect(list), ui.scope_id().with(("palette-row", i)), Sense::click());
            if i == self.index {
                clip.rect_filled(r, kit::RADIUS_SM, p.accent_soft);
            } else if resp.hovered() {
                clip.rect_filled(r, kit::RADIUS_SM, p.bg_hover);
            }
            let command = e.kind == "command";
            let key_font = if command { (sans(13.0, 500), sans(13.0, 600)) } else { (mono(12.0, 500), mono(12.0, 600)) };
            let key = marked(&clip, &e.label, *ls, key_font, p.text, p);
            let kw = key.size().x;
            clip.galley(pos2(r.left() + 9.0, r.center().y - key.size().y / 2.0), key, p.text);
            let hint_w = if e.hint.is_empty() { 0.0 } else { kbd(&clip, p, pos2(r.right() - 9.0, r.center().y), e.hint) + 9.0 };
            if !e.sub.is_empty() {
                let room = r.width() - 18.0 - kw - 9.0 - hint_w;
                let sub = super::canvas::truncate(&e.sub, room, |s| clip.layout_no_wrap(s.into(), sans(12.0, 400), p.text_dim).size().x);
                let g = marked(&clip, &sub, if sub == e.sub { *ss } else { None }, (sans(12.0, 400), sans(12.0, 600)), p.text_dim, p);
                clip.galley(pos2(r.left() + 9.0 + kw + 9.0, r.center().y - g.size().y / 2.0 + 0.5), g, p.text_dim);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                chosen = Some(e.action.clone());
            }
            y += row_h(e.kind);
        }

        // `.palette-foot`: the pinned line, ⇧ Enter.
        if let Some(e) = &pinned {
            let fr = Rect::from_min_max(pos2(inner.left() + 1.0, inner.bottom() - 1.0 - foot_h + 1.0), inner.max - vec2(1.0, 1.0));
            painter.hline(inner.x_range(), fr.top() - 1.0, Stroke::new(1.0, p.border));
            let fresp = child.interact(fr, ui.scope_id().with("palette-foot"), Sense::click());
            painter.rect_filled(fr, egui::CornerRadius { nw: 0, ne: 0, sw: 9, se: 9 }, kit::mix(p.bg_panel, p.bg_hover, kit::hover(ui, &fresp)));
            let lw = tw(&e.label, &sans(13.0, 400));
            painter.text(pos2(fr.left() + 14.0, fr.center().y), Align2::LEFT_CENTER, &e.label, sans(13.0, 400), p.text);
            painter.text(pos2(fr.left() + 14.0 + lw + 9.0, fr.center().y + 0.5), Align2::LEFT_CENTER, &e.sub, sans(12.0, 400), p.text_dim);
            kbd(&painter, p, pos2(fr.right() - 14.0, fr.center().y), tr("⇧ Enter", "⇧ Entrée"));
            if fresp.clicked() {
                chosen = Some(e.action.clone());
            }
        }
        if let Some(pic) = pic {
            pic.end(&ctx);
        }
        if !self.open {
            return None;
        }
        if chosen.is_some() {
            self.leaving = ui.ctx().graphics(|g| {
                g.get(layer).map_or(Vec::new(), |l| l.all_entries().skip(start).filter(|c| !matches!(c.shape.texture_id(), egui::TextureId::User(_))).cloned().collect())
            });
            self.close(now, false);
        }
        chosen
    }
}

/// Text with the matched part in the accent, at 600 (`mark`).
fn marked(painter: &egui::Painter, text: &str, span: Option<(usize, usize)>, (font, bold): (egui::FontId, egui::FontId), color: Color32, p: &Colors) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let chars: Vec<char> = text.chars().collect();
    let plain = egui::TextFormat { font_id: font.clone(), color, ..Default::default() };
    match span.filter(|(a, b)| a < b && *b <= chars.len()) {
        Some((a, b)) => {
            job.append(&chars[..a].iter().collect::<String>(), 0.0, plain.clone());
            job.append(&chars[a..b].iter().collect::<String>(), 0.0, egui::TextFormat { font_id: bold, color: p.accent, ..Default::default() });
            job.append(&chars[b..].iter().collect::<String>(), 0.0, plain);
        }
        None => job.append(text, 0.0, plain),
    }
    painter.layout_job(job)
}

/// `.kbd-hint`, right-aligned on `right_mid`; answers its width.
fn kbd(painter: &egui::Painter, p: &Colors, right_mid: egui::Pos2, text: &str) -> f32 {
    let g = painter.layout_no_wrap(text.to_string(), sans(11.0, 400), p.text_faint);
    let w = (g.size().x + 8.0 + 2.0).max(16.0);
    let r = Rect::from_min_size(pos2(right_mid.x - w, right_mid.y - 8.0), vec2(w, 16.0));
    painter.rect(r, 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    painter.galley(r.center() - g.size() / 2.0, g, p.text_faint);
    w
}

/// `filterNodes`'s test: a match that is not letters scattered about.
pub fn answers(text: &str, q: &str) -> bool {
    let m = fuzzy::matches(text, q);
    m.score > 0.0 && m.tier != Some(Tier::Scattered)
}

/// `.palette-group` after the first: 9 + 3 px of padding around its line,
/// 29.94 px in Chrome.
const GROUP_H: f32 = 29.94;

/// `.palette-list li`: 7 px of padding above and below a line, which a
/// command's label (Inter at --fs-sm) makes 32.84 px high in Chrome and a
/// name (JetBrains Mono at --fs-xs) 32.39 px.
fn row_h(kind: &str) -> f32 {
    if kind == "command" { 32.84 } else { 32.39 }
}
