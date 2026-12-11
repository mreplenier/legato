//! settings.js natively: the DSS instances and their API keys, GitLab,
//! Snowflake, the appearance, the SQL editor's rules and where all of it is
//! stored — in tabs down the left of a sheet, one pane at a time, grown out
//! of the top bar's island (morphPop) and folded back into it.
//!
//! The page's two rules hold. The server never sends a secret back, so a
//! key field starts empty, dots for a placeholder when one is configured,
//! and is sent only once it was touched — touched and emptied, it deletes
//! the key. And where each secret comes from is said under its field, since
//! a key an export overrides looks like one that saved until it is used.

use std::sync::Arc;

use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::Task;
use super::kit::{self, Icon, Item};
use super::motion::{self, Look};
use super::theme::{Palette, mono, sans};
use crate::i18n::tr;
use crate::ui::Server;
use crate::ui::history::Answer;
use crate::ui::settings::{GitLabUpdate, InstanceUpdate, SecretState, SettingsResponse, SettingsUpdate, SnowflakeTest, SnowflakeUpdate, TestResult};

/// The tabs, in the page's order.
const TABS: [(Icon, &str, &str); 6] = [
    (Icon::TabInstances, "Instances", "Instances"),
    (Icon::TabRepo, "GitLab", "GitLab"),
    (Icon::TabSnowflake, "Snowflake", "Snowflake"),
    (Icon::TabAppearance, "Appearance", "Apparence"),
    (Icon::TabSql, "SQL editor", "Éditeur SQL"),
    (Icon::TabStorage, "Storage", "Stockage"),
];

/// `line-height: 1.45` at --fs-xs, and at --fs-sm.
const LINE: f32 = 12.0 * 1.45;
const LINE_SM: f32 = 13.0 * 1.45;

/// Each choice: its value, then its words in English and in French.
type Choice = (&'static str, &'static str, &'static str);
const THEMES: [Choice; 4] = [("", "The last chosen", "Le dernier choisi"), ("light", "Light", "Clair"), ("dark", "Dark", "Sombre"), ("system", "The system's", "Celui du système")];
const NAME_CASES: [Choice; 3] = [("", "As the schema writes them", "Tels que le schéma les écrit"), ("upper", "In UPPERCASE", "En MAJUSCULES"), ("lower", "In lowercase", "En minuscules")];
const KEYWORD_CASES: [Choice; 3] = [("", "As written", "Tels qu'écrits"), ("upper", "In UPPERCASE", "En MAJUSCULES"), ("lower", "In lowercase", "En minuscules")];
/// Each language is named in itself.
const LANGUAGES: [Choice; 2] = [("", "English", "English"), ("fr", "Français", "Français")];

/// The words of `choices`, in the interface language.
fn shown(choices: &[Choice]) -> Vec<&'static str> {
    choices.iter().map(|c| tr(c.1, c.2)).collect()
}

/// The words of the choice whose value is `value`.
fn shown_of(choices: &[Choice], value: &str) -> &'static str {
    choices.iter().find(|c| c.0 == value).map_or("", |c| tr(c.1, c.2))
}
const ROLES: [&str; 2] = ["design", "automation"];
const DOTS: &str = "••••••••••••••••";

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Plain,
    Warn,
    Ok,
    Error,
}

/// A line under a field: its words, those in code marked.
type Line = Vec<(String, bool)>;

/// The two secrets do not share a gender in French — une clé, un jeton —
/// and every French sentence agrees with its subject.
struct Words {
    noun: &'static str,
    none: &'static str,
    given: &'static str,
    set: &'static str,
    it: &'static str,
}

const KEY_WORDS: Words = Words { noun: "clé", none: "Aucune", given: "Fournie", set: "Configurée", it: "la" };
const TOKEN_WORDS: Words = Words { noun: "jeton", none: "Aucun", given: "Fourni", set: "Configuré", it: "le" };

impl Words {
    /// The noun in English.
    fn noun_en(&self) -> &'static str {
        if self.noun == "clé" { "key" } else { "token" }
    }
}

/// A secret's field: what is typed, whether it was, and what the server
/// said of the value it has.
struct Secret {
    text: String,
    touched: bool,
    configured: bool,
    from_env: bool,
    state: (Line, Tone),
}

impl Secret {
    fn of(s: &SecretState, w: &Words) -> Secret {
        Secret { text: String::new(), touched: false, configured: s.configured, from_env: s.from_env, state: secret_line(s, w) }
    }

    /// null leaves it alone, an empty string deletes it.
    fn sent(&self) -> Option<String> {
        self.touched.then(|| self.text.clone())
    }
}

/// `secretStateHTML` and `stateClass`: where the effective value comes
/// from and what the next save does about it — amber when something needs
/// attention, green when it is settled.
fn secret_line(s: &SecretState, w: &Words) -> (Line, Tone) {
    let t = |x: String| (x, false);
    let env = (s.env_var.clone(), true);
    if s.from_env {
        (vec![t(tr("Given by ".into(), format!("{} par ", w.given))), env, t(tr(": this field has no effect while the variable is set.", " : ce champ reste sans effet tant que la variable est définie.").into())], Tone::Warn)
    } else if s.configured && s.in_file {
        (vec![t(tr("In plain text in ", "En clair dans ").into()), ("config.json".into(), true), t(tr(" — the next save will move it into the keychain.".into(), format!(" — le prochain enregistrement {} déplacera dans le trousseau.", w.it)))], Tone::Warn)
    } else if s.configured {
        (vec![t(format!("{} ({}).", tr("Configured", w.set), s.source))], Tone::Ok)
    } else {
        (
            vec![
                t(tr(format!("No {}. Enter it here, or export ", w.noun_en()), format!("{} {}. Saisissez-{} ici, ou exportez ", w.none, w.noun, w.it))),
                env,
                t(tr(" to keep it off the disk.".into(), format!(" pour {} garder hors du disque.", w.it))),
            ],
            Tone::Plain,
        )
    }
}

/// One `.instance-card`.
struct Card {
    /// Stays with the card when one above it is removed.
    uid: u64,
    name: String,
    url: String,
    role: String,
    insecure: bool,
    key: Secret,
    vars: String,
    /// Added in this form (`data-new`).
    fresh: bool,
    test: Option<Task<TestResult>>,
}

/// One switch of the SQL editor: what the rules are comes from dss.
struct Rule {
    id: &'static str,
    title: &'static str,
    detail: &'static str,
    level: &'static str,
    recipe: bool,
    on: bool,
}

/// The form, as `render` fills it from the server's snapshot.
struct Form {
    cards: Vec<Card>,
    removed: bool,
    default: String,
    gl_url: String,
    gl_group: String,
    gl_token: Secret,
    ignore_run_as: bool,
    theme: String,
    language: String,
    sql_keywords: String,
    sql_names: String,
    format: Vec<Rule>,
    lint: Vec<Rule>,
    sf_account: String,
    sf_warehouse: String,
    sf_role: String,
    sf_database: String,
    sf_schema: String,
    sf_connections: String,
    sf_token: Secret,
    sf_test: Option<Task<Answer<SnowflakeTest>>>,
    /// Some field changed since the render (`data-dirty`).
    touched: bool,
}

/// What a confirmation is about.
#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    Close,
    Remove(u64),
}

/// Which select's list is open.
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Role(u64),
    Default,
    Theme,
    Language,
    Names,
    Keywords,
}

/// What a save tells the window.
pub struct Saved {
    pub theme: String,
    /// The instances that have a key, by name.
    pub usable: Vec<String>,
}

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    /// Opening or closing since then, out of the island or back into it
    /// when there is one; `None` once still.
    pop: Option<(bool, f64)>,
    /// `kit::settle` of the opening.
    settle: u8,
    island: Option<Rect>,
    /// When the scrim went, for its copy that fades out.
    gone: Option<f64>,
    tab: usize,
    held: Option<SettingsResponse>,
    form: Option<Form>,
    status: Option<(String, Tone)>,
    scroll: f32,
    menu: Option<Menu>,
    /// What the open list chose, for the pane to take.
    choice: Option<(Menu, usize)>,
    confirm: Option<(Confirm, f64)>,
    next_uid: u64,
    focus: bool,
    /// A card just added, which `focus()` brings to the middle of the body.
    reveal: Option<u64>,
}

impl Settings {
    /// `open`: out of the island `from` (the top bar's, when it is drawn),
    /// the form read afresh; the tab is where it was left.
    pub fn open(&mut self, server: &Server, from: Option<Rect>, now: f64) {
        if self.open {
            return;
        }
        self.open = true;
        self.pop = Some((true, now));
        self.settle = kit::SETTLE;
        self.island = from;
        self.gone = None;
        self.menu = None;
        self.confirm = None;
        self.status = None;
        let held = server.settings();
        self.render(&held);
        self.held = Some(held);
        self.focus = self.tab == 0;
    }

    /// Whether the top bar leaves the island's place to the sheet
    /// (`.pop-open`): while it is open, and while it folds back into it.
    /// Read at `now`, as `PaletteState::island_hidden`.
    pub fn pop_open(&self, now: f64) -> bool {
        self.open || (self.island.is_some() && self.pop.is_some_and(|(_, since)| ((now - since) as f32) < kit::DUR_MORPH))
    }

    fn close(&mut self, now: f64) {
        self.open = false;
        self.menu = None;
        self.confirm = None;
        self.gone = Some(now);
        // Without an island, the sheet goes at once (morphPop's update).
        self.pop = self.island.is_some().then_some((false, now));
    }

    /// `requestClose`: an accidental Escape does not throw away a key just
    /// typed, which cannot be read back from anywhere.
    fn request_close(&mut self, now: f64) {
        if self.dirty() {
            self.confirm = Some((Confirm::Close, now));
        } else {
            self.close(now);
        }
    }

    fn dirty(&self) -> bool {
        let Some(f) = &self.form else { return false };
        f.touched || f.removed || f.cards.iter().any(|c| c.fresh) || Some(f.default.as_str()) != self.held.as_ref().map(|h| h.default_instance.as_str())
    }

    /// `markDirty`: a change takes "Saved." away.
    fn changed(&mut self) {
        if let Some(f) = &mut self.form {
            f.touched = true;
        }
        if self.status.as_ref().is_some_and(|s| s.1 == Tone::Ok) {
            self.status = None;
        }
    }

    /// `render`: the form from a snapshot, every touch forgotten.
    fn render(&mut self, h: &SettingsResponse) {
        let mut cards = vec![];
        for inst in &h.instances {
            self.next_uid += 1;
            cards.push(Card {
                uid: self.next_uid,
                name: inst.name.clone(),
                url: inst.url.clone(),
                role: if inst.role.is_empty() { "design".into() } else { inst.role.clone() },
                insecure: inst.insecure_skip_verify,
                key: Secret::of(&inst.key, &KEY_WORDS),
                vars: inst.variables.clone(),
                fresh: false,
                test: None,
            });
        }
        let names: Vec<&str> = cards.iter().map(|c| c.name.trim()).filter(|n| !n.is_empty()).collect();
        let default = if names.contains(&h.default_instance.as_str()) { h.default_instance.clone() } else { String::new() };
        let sf = &h.snowflake;
        let rule = |id, title, detail, level, recipe, on| Rule { id, title, detail, level, recipe, on };
        self.form = Some(Form {
            cards,
            removed: false,
            default,
            gl_url: h.gitlab.url.clone(),
            gl_group: h.gitlab.group.clone(),
            gl_token: Secret::of(&h.gitlab.token, &TOKEN_WORDS),
            ignore_run_as: h.ignore_run_as,
            theme: h.theme.clone(),
            language: h.language.clone(),
            sql_keywords: h.sql_keywords.clone(),
            sql_names: h.sql_names.clone(),
            format: h.sql_format.iter().map(|s| rule(s.item.id, s.item.title(), s.item.detail(), "", false, s.on)).collect(),
            lint: h.sql_lint.iter().map(|s| rule(s.item.id, s.item.title(), s.item.detail(), s.item.level, s.item.recipe, s.on)).collect(),
            sf_account: sf.account.clone(),
            sf_warehouse: sf.warehouse.clone(),
            sf_role: sf.role.clone(),
            sf_database: sf.database.clone(),
            sf_schema: sf.schema.clone(),
            sf_connections: sf.connections.join(", "),
            sf_token: Secret::of(&sf.token, &TOKEN_WORDS),
            sf_test: None,
            touched: false,
        });
    }

    /// `snowflakeForm`.
    fn snowflake_form(f: &Form) -> SnowflakeUpdate {
        SnowflakeUpdate {
            account: f.sf_account.trim().into(),
            warehouse: f.sf_warehouse.trim().into(),
            role: f.sf_role.trim().into(),
            database: f.sf_database.trim().into(),
            schema: f.sf_schema.trim().into(),
            connections: f.sf_connections.split(',').map(str::trim).filter(|c| !c.is_empty()).map(String::from).collect(),
            token: f.sf_token.sent(),
        }
    }

    /// `save`: the whole form, whichever tab is showing.
    fn save(&mut self, server: &Server) -> Option<Saved> {
        let f = self.form.as_ref()?;
        if f.cards.is_empty() {
            self.status = Some((tr("At least one instance is needed.", "Au moins une instance est nécessaire.").into(), Tone::Error));
            return None;
        }
        let off = |rules: &[Rule]| rules.iter().filter(|r| !r.on).map(|r| r.id.to_string()).collect();
        let body = SettingsUpdate {
            instances: f
                .cards
                .iter()
                .map(|c| InstanceUpdate { name: c.name.trim().into(), url: c.url.trim().into(), role: c.role.clone(), insecure_skip_verify: c.insecure, api_key: c.key.sent(), variables: Some(c.vars.clone()) })
                .collect(),
            gitlab: Some(GitLabUpdate { url: f.gl_url.trim().into(), group: f.gl_group.trim().into(), token: f.gl_token.sent() }),
            default_instance: f.default.clone(),
            mirror_root: self.held.as_ref().map(|h| h.mirror_root.clone()).unwrap_or_default(),
            ignore_run_as: Some(f.ignore_run_as),
            theme: Some(f.theme.clone()),
            language: Some(f.language.clone()),
            sql_keywords: Some(f.sql_keywords.clone()),
            sql_names: Some(f.sql_names.clone()),
            snowflake: Some(Self::snowflake_form(f)),
            sql_format_off: Some(off(&f.format)),
            sql_lint_off: Some(off(&f.lint)),
        };
        match server.save_settings(body) {
            Ok(h) => {
                self.render(&h);
                self.status = Some((tr("Saved.", "Enregistré.").into(), Tone::Ok));
                let saved = Saved { theme: h.theme.clone(), usable: h.instances.iter().filter(|i| i.key.configured).map(|i| i.name.clone()).collect() };
                self.held = Some(h);
                Some(saved)
            }
            Err((_, e)) => {
                let text = if e.hint.is_empty() { e.error } else { format!("{} — {}", e.error, e.hint) };
                self.status = Some((text, Tone::Error));
                None
            }
        }
    }

    /// The sheet, over everything, while it is open or folding back.
    /// `island` is the top bar's, where it stands now. Answers a save.
    pub fn ui(&mut self, ui: &mut Ui, server: &Server, p: &Palette, full: Rect, island: &[Item]) -> Option<Saved> {
        let now = ui.input(|i| i.time);
        self.scrim_ghost(ui, p, full, now);
        let d = kit::DUR_MORPH;
        if kit::settle(&mut self.settle)
            && let Some((true, since)) = &mut self.pop
        {
            *since = now - 1.0 / 60.0;
        }
        let t = self.pop.map_or(d, |(_, since)| (now - since) as f32);
        if t >= d {
            self.pop = None;
        } else {
            ui.ctx().request_repaint();
        }
        if !self.open && self.pop.is_none() {
            return None;
        }
        let card = Rect::from_center_size(full.center(), vec2(900.0f32.min(full.width() - 48.0), 700.0f32.min(full.height() - 48.0)));
        let mut saved = None;
        egui::Area::new(ui.scope_id().with("settings")).order(egui::Order::Foreground).fixed_pos(full.min).show(ui.ctx(), |ui| {
            // `.sheet`: the scrim takes every click, and closes on its own.
            let scrim = ui.allocate_rect(full, Sense::click());
            if self.open {
                let a = kit::progress(ui, now, self.pop.map_or(now - 1.0, |(_, s)| s), 0.0, kit::DUR, kit::ease);
                ui.painter().rect_filled(full, 0.0, kit::scrim(p).gamma_multiply(a));
            }
            let (boxed, island_a, card_a) = match (self.pop, self.island) {
                (Some((opening, _)), Some(from)) => motion::pop(opening, t, from, card),
                _ => (card, 0.0, 1.0),
            };
            let morphing = self.pop.is_some() && self.island.is_some();
            if morphing {
                // `::view-transition-group(pop)`: the box carries the shape,
                // the island's picture and the sheet's trade places in it.
                kit::surface(ui.painter(), boxed, kit::RADIUS_LG, p);
                ui.painter().rect_stroke(boxed, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
                if island_a > 0.0
                    && let Some(from) = self.island
                {
                    let pic = motion::begin(ui, Look { opacity: island_a, clip: Some(boxed), blur: motion::pop_blur(matches!(self.pop, Some((false, _))), true, island_a), ..motion::STILL });
                    kit::island(ui, p, from.min, island);
                    motion::end(ui, pic);
                }
            }
            // Without an island, the card's own `rise`.
            let look = if !morphing && self.pop.is_some() {
                let e = kit::ease_morph(t / d);
                Look { opacity: e, shift: vec2(0.0, -10.0 * (1.0 - e)), clip: None, blur: motion::into(e) }
            } else {
                // The sheet's picture pinned to the box's top left
                // (`object-position: left top`), clipped to it.
                let shift = if morphing { boxed.min - card.min } else { vec2(0.0, 0.0) };
                Look { opacity: card_a, shift, clip: morphing.then(|| Rect::from_min_size(card.min, boxed.size()).shrink(1.0)), blur: motion::pop_blur(matches!(self.pop, Some((false, _))), false, card_a) }
            };
            let held = ui.allocate_rect(card, Sense::click());
            let pic = motion::begin(ui, look);
            saved = self.card(ui, server, p, card, now);
            motion::end(ui, pic);
            if self.open && self.confirm.is_none() && scrim.clicked() && !held.hovered() {
                self.request_close(now);
            }
            if let Some((what, since)) = self.confirm {
                match confirm(ui, p, full, what_said(what, self.form.as_ref()), now - since) {
                    Some(true) => {
                        self.confirm = None;
                        match what {
                            Confirm::Close => self.close(now),
                            Confirm::Remove(uid) => self.remove(uid),
                        }
                    }
                    Some(false) => self.confirm = None,
                    None => {}
                }
            }
        });
        // A sheet being put away hears nothing more.
        if !self.open {
            return None;
        }
        // The sheet's own keys: Escape asks to close, Ctrl+Enter saves.
        let (esc, enter) = ui.ctx().input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::Escape), i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)));
        if esc {
            if self.menu.is_some() {
                self.menu = None;
            } else if self.confirm.is_some() {
                self.confirm = None;
            } else {
                self.request_close(now);
            }
        } else if enter && self.confirm.is_none() {
            saved = self.save(server);
        }
        saved
    }

    /// The scrim's copy, fading out over --dur once the sheet closed.
    fn scrim_ghost(&mut self, ui: &Ui, p: &Palette, full: Rect, now: f64) {
        let Some(at) = self.gone else { return };
        // `fadeScrim` does nothing under reduced motion.
        let a = if kit::still() { 0.0 } else { 1.0 - kit::progress(ui, now, at, 0.0, kit::DUR, kit::ease) };
        if a <= 0.0 {
            self.gone = None;
            return;
        }
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("settings-ghost")));
        painter.rect_filled(full, 0.0, kit::scrim(p).gamma_multiply(a));
    }

    fn remove(&mut self, uid: u64) {
        if let Some(f) = &mut self.form {
            f.cards.retain(|c| c.uid != uid);
            f.removed = true;
        }
        self.changed();
    }

    /// `.sheet-card.settings-card`: the head, the tabs and their pane, the
    /// foot that stays put.
    fn card(&mut self, ui: &mut Ui, server: &Server, p: &Palette, card: Rect, now: f64) -> Option<Saved> {
        let painter = ui.painter().clone();
        let lift: &[(i8, u8, f32)] = if p.dark { &[(1, 3, 0.30), (12, 32, 0.38)] } else { &[(1, 3, 0.05), (12, 32, 0.08)] };
        let shade = if p.dark { Color32::BLACK } else { Color32::from_rgb(16, 18, 22) };
        for &(y, blur, a) in lift {
            painter.add(egui::epaint::Shadow { offset: [0, y], blur, spread: 0, color: shade.gamma_multiply(a) }.as_shape(card, kit::RADIUS_LG));
        }
        painter.rect_filled(card, kit::RADIUS_LG, p.bg_elevated);
        if p.dark {
            painter.hline((card.left() + kit::RADIUS_LG)..=(card.right() - kit::RADIUS_LG), card.top() + 1.5, Stroke::new(1.0, Color32::from_white_alpha(13)));
        }
        let inner = card.shrink(1.0);

        // `.sheet-head`: the title, and × 13 px in.
        let head_b = inner.top() + 50.0;
        let mut title = egui::text::LayoutJob::single_section(tr("Settings", "Réglages").into(), egui::TextFormat { font_id: sans(14.0, 550), color: p.text, extra_letter_spacing: -0.012 * 14.0, ..Default::default() });
        title.wrap.max_width = f32::INFINITY;
        let g = painter.layout_job(title);
        painter.galley(pos2(inner.left() + 16.0, inner.top() + 25.0 - g.size().y / 2.0), g, p.text);
        let x_r = Rect::from_min_size(pos2(inner.right() - 13.0 - 24.0, inner.top() + 13.0), vec2(24.0, 24.0));
        if icon_button(ui, &painter, p, x_r, ui.scope_id().with("sheet-close"), Glyph::Cross) && self.open && self.confirm.is_none() {
            self.request_close(now);
        }
        painter.hline(inner.x_range(), head_b + 0.5, Stroke::new(1.0, p.border));

        // `.sheet-foot`, on the panel's ground.
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 51.0), inner.max);
        painter.rect_filled(foot, CornerRadius { nw: 0, ne: 0, sw: kit::RADIUS_LG as u8 - 1, se: kit::RADIUS_LG as u8 - 1 }, p.bg_panel);
        painter.hline(inner.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));

        // `.sheet-nav`: 190 px down the left, a 30 px tab each.
        let split = Rect::from_min_max(pos2(inner.left(), head_b + 1.0), pos2(inner.right(), foot.top() - 1.0));
        let nav = Rect::from_min_max(split.min, pos2(split.left() + 190.0, split.bottom()));
        painter.rect_filled(nav.with_max_x(nav.right() - 1.0), 0.0, p.bg_panel);
        painter.vline(nav.right() - 0.5, nav.y_range(), Stroke::new(1.0, p.border));
        for (k, (icon, en, fr)) in TABS.iter().enumerate() {
            let label = tr(*en, *fr);
            let r = Rect::from_min_size(pos2(nav.left() + 10.0, nav.top() + 10.0 + k as f32 * 32.0), vec2(nav.width() - 1.0 - 20.0, 30.0));
            let id = ui.scope_id().with(("sheet-tab", k));
            let resp = ui.interact(r, id, Sense::click());
            let on = self.tab == k;
            let hover = kit::fade(ui, id, resp.hovered() && !on);
            let lit = kit::fade(ui, id.with("on"), on);
            painter.rect_filled(r, kit::RADIUS, kit::mix(p.bg_hover.gamma_multiply(hover), p.bg_active, lit));
            let ink = kit::mix(p.text_dim, p.text, hover.max(lit));
            icon.paint(ui, pos2(r.left() + 9.0 + 7.5, r.center().y), ink);
            painter.text(pos2(r.left() + 9.0 + 15.0 + 9.0, r.center().y), Align2::LEFT_CENTER, label, sans(13.0, if on { 500 } else { 400 }), ink);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() && self.open {
                self.tab = k;
                self.scroll = 0.0;
                self.menu = None;
            }
        }

        // `.sheet-body`, scrolling on its own.
        let body = Rect::from_min_max(pos2(nav.right(), split.top()), split.max);
        let clip = ui.clip_rect();
        ui.set_clip_rect(body.intersect(clip));
        let bp = ui.painter().clone();
        let (x, w) = (body.left() + 16.0, body.width() - 32.0);
        let top = body.top() + 4.0 - self.scroll;
        let bottom = self.pane(ui, server, &bp, p, x, top, w, now);
        let content = bottom + 16.0 + self.scroll - body.top();
        if ui.rect_contains_pointer(body) && self.menu.is_none() {
            self.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        self.scroll = self.scroll.clamp(0.0, (content - body.height()).max(0.0));
        ui.set_clip_rect(clip);

        // The foot: the status, then Cancel and Save.
        let mid = foot.center().y;
        let (save, cancel) = (tr("Save", "Enregistrer"), tr("Cancel", "Annuler"));
        let save_w = btn_width(&painter, save, 13.0, true);
        let save_r = Rect::from_min_size(pos2(foot.right() - 13.0 - save_w, mid - 14.5), vec2(save_w, 29.0));
        let cancel_w = btn_width(&painter, cancel, 13.0, false);
        let cancel_r = Rect::from_min_size(pos2(save_r.left() - 8.0 - cancel_w, mid - 14.5), vec2(cancel_w, 29.0));
        if let Some((text, tone)) = &self.status {
            let font = sans(12.0, 400);
            let room = cancel_r.left() - 8.0 - (foot.left() + 13.0);
            // `white-space: nowrap`: a server's line breaks are spaces.
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = super::canvas::truncate(&text, room, |s| painter.layout_no_wrap(s.into(), font.clone(), p.text).size().x);
            painter.text(pos2(foot.left() + 13.0, mid), Align2::LEFT_CENTER, text, font, tone_color(p, *tone));
        }
        let mut saved = None;
        let live = self.open && self.confirm.is_none();
        if button(ui, &painter, p, cancel_r, ui.scope_id().with("sheet-cancel"), cancel, Btn::Quiet, live) {
            self.request_close(now);
        }
        if button(ui, &painter, p, save_r, ui.scope_id().with("sheet-save"), save, Btn::Primary, live) {
            saved = self.save(server);
        }
        painter.rect_stroke(card, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);

        // A select's list, over the rest.
        if let Some(m) = self.menu {
            self.menu_ui(ui, p, m);
        }
        saved
    }

    /// The pane of the tab showing, from `y`; answers where it ends.
    #[allow(clippy::too_many_arguments)]
    fn pane(&mut self, ui: &mut Ui, server: &Server, painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, now: f64) -> f32 {
        let Some(mut f) = self.form.take() else { return y };
        let live = self.open && self.confirm.is_none();
        let mut changed = false;
        let mut y = y + 16.0;
        match self.tab {
            0 => {
                // `DSS instances`, with « + Add » on its row.
                let add_label = tr("+ Add", "+ Ajouter");
                let add_w = btn_width(painter, add_label, 9.0, false);
                let add = Rect::from_min_size(pos2(x + w - add_w, y), vec2(add_w, 27.0));
                h3(painter, p, x, y + (27.0 - LINE_SM) / 2.0, tr("DSS instances", "Instances DSS"));
                if button(ui, painter, p, add, ui.scope_id().with("instance-add"), add_label, Btn::Quiet, live) {
                    self.next_uid += 1;
                    let key = SecretState { configured: false, source: String::new(), env_var: tr("LEGATO_<NAME>_API_KEY", "LEGATO_<NOM>_API_KEY").into(), from_env: false, in_file: false };
                    f.cards.push(Card { uid: self.next_uid, name: String::new(), url: String::new(), role: "design".into(), insecure: false, key: Secret::of(&key, &KEY_WORDS), vars: String::new(), fresh: true, test: None });
                    ui.memory_mut(|m| m.request_focus(ui.make_persistent_id(("set-name", self.next_uid))));
                    self.reveal = Some(self.next_uid);
                    changed = true;
                }
                y += 27.0 + 4.0;
                y += note(painter, p, x, y, w, tr("Only a *design* instance can be changed. The *automation* instances (int, rec, prod) are treated as read-only, so that an accidental write there is impossible and not merely discouraged.", "Seule une instance *design* est modifiable. Les instances *automation* (int, rec, prod) sont traitées en lecture seule, pour qu'une écriture accidentelle y soit impossible et pas seulement déconseillée.")) + 12.0;
                let mut remove = None;
                for c in &mut f.cards {
                    if self.reveal == Some(c.uid) {
                        // Its name field, 12 px into the card, centred; the
                        // scroll's clamp keeps it from going past the end.
                        let body_mid = ui.clip_rect().center().y;
                        self.scroll += y + 12.0 + 14.5 - body_mid;
                        self.reveal = None;
                        ui.ctx().request_repaint();
                    }
                    let (bottom, ch, rm) = card_ui(ui, server, painter, p, x, y, w, c, &mut self.menu, live, std::mem::take(&mut self.focus));
                    y = bottom + 9.0;
                    changed |= ch;
                    if rm {
                        remove = Some((c.uid, c.name.trim().to_string()));
                    }
                }
                if let Some((uid, _)) = remove {
                    self.confirm = Some((Confirm::Remove(uid), now));
                }
                y -= 9.0;
                // `refreshDefaultOptions`: a default no longer typed in the
                // form is not offered.
                let names: Vec<String> = f.cards.iter().map(|c| c.name.trim().to_string()).filter(|n| !n.is_empty()).collect();
                if !names.contains(&f.default) {
                    f.default.clear();
                }
                let mut options = vec![tr("(first design instance)", "(première instance design)").to_string()];
                options.extend(names);
                let shown = if f.default.is_empty() { options[0].clone() } else { f.default.clone() };
                y += 13.0;
                inline_select(ui, painter, p, x, y, w, tr("Default instance", "Instance par défaut"), &shown, &options.iter().map(String::as_str).collect::<Vec<_>>(), None, Menu::Default, &mut self.menu, live);
                y += 27.0 + 16.0;
                section_rule(painter, p, x, y, w);
                y += 1.0 + 16.0;

                h3(painter, p, x, y, tr("Comparison", "Comparaison"));
                y += LINE_SM + 4.0;
                y += note(painter, p, x, y, w, tr("An *automation* instance usually runs its scenarios under a service account: the run-as user then differs everywhere, without saying anything about what the scenario does.", "Une instance *automation* exécute d'ordinaire ses scénarios sous un compte de service : l'utilisateur d'exécution y diffère alors partout, sans rien dire de ce que fait le scénario.")) + 12.0;
                changed |= check_row(ui, painter, p, x, y, ("run-as", 0), tr("Do not compare the scenarios' run-as user", "Ne pas comparer l'utilisateur d'exécution des scénarios («\u{a0}run as\u{a0}»)"), &mut f.ignore_run_as, live);
                y += LINE + 4.0;
            }
            1 => {
                h3(painter, p, x, y, "GitLab");
                y += LINE_SM + 4.0;
                y += note(painter, p, x, y, w, tr("A mirror repository per project, so that several people can work in parallel without stealing each other's current branch on the DSS side.", "Dépôt miroir par projet, pour travailler à plusieurs en parallèle sans se voler la branche courante côté DSS.")) + 12.0;
                let half = (w - 11.0) / 2.0;
                label(painter, p, x, y, "URL", None);
                label(painter, p, x + half + 11.0, y, tr("Group", "Groupe"), None);
                let r = Rect::from_min_size(pos2(x, y + LINE + 5.0), vec2(half, 29.0));
                changed |= text_field(ui, painter, p, r, "set-gl-url", &mut f.gl_url, "https://gitlab.example.com", false, live);
                changed |= text_field(ui, painter, p, r.translate(vec2(half + 11.0, 0.0)), "set-gl-group", &mut f.gl_group, "data", false, live);
                y = r.bottom() + 11.0;
                let lh = label(painter, p, x, y, tr("Personal access token", "Jeton d'accès personnel"), Some("scope api"));
                let r = Rect::from_min_size(pos2(x, y + lh + 5.0), vec2(w, 29.0));
                let hint = if f.gl_token.configured { DOTS } else { "glpat-…" };
                changed |= secret_field(ui, painter, p, r, "set-gl-token", &mut f.gl_token, hint, live);
                y = r.bottom() + 5.0;
                y += state_line(painter, p, x, y, w, &f.gl_token.state.0, f.gl_token.state.1) + 4.0;
            }
            2 => {
                h3(painter, p, x, y, "Snowflake direct");
                y += LINE_SM + 4.0;
                y += note(painter, p, x, y, w, tr("Read the datasets of the DSS connections named here directly in Snowflake, with your token, rather than through DSS: preview, filters, sorts, counts and script runs. Read-only; the rights are the token's.", "Lire les datasets des connexions DSS nommées ici directement dans Snowflake, avec votre jeton, plutôt qu'à travers DSS : aperçu, filtres, tris, comptages et exécution des scripts. Lecture seule ; les droits sont ceux du jeton."));
                let half = (w - 11.0) / 2.0;
                // `.field-group`: 18 px above, its title, 11 px between.
                y += 18.0;
                group_title(painter, p, x, y, tr("Connection", "Connexion"));
                y += 11.0 * 1.45 + 11.0;
                label(painter, p, x, y, tr("Account", "Compte"), None);
                let r = Rect::from_min_size(pos2(x, y + LINE + 5.0), vec2(w, 29.0));
                changed |= text_field(ui, painter, p, r, "set-sf-account", &mut f.sf_account, "xy12345.eu-west-1", true, live);
                y = r.bottom() + 11.0;
                label(painter, p, x, y, tr("Warehouse", "Entrepôt (warehouse)"), None);
                let lh = label(painter, p, x + half + 11.0, y, tr("Role", "Rôle"), Some(tr("optional", "facultatif")));
                let r = Rect::from_min_size(pos2(x, y + LINE + 5.0), vec2(half, 29.0));
                changed |= text_field(ui, painter, p, r, "set-sf-warehouse", &mut f.sf_warehouse, "", true, live);
                let r2 = Rect::from_min_size(pos2(x + half + 11.0, y + lh + 5.0), vec2(half, 29.0));
                changed |= text_field(ui, painter, p, r2, "set-sf-role", &mut f.sf_role, "", true, live);
                y = r2.bottom() + 18.0;
                group_title(painter, p, x, y, tr("Default location", "Emplacement par défaut"));
                y += 11.0 * 1.45 + 11.0;
                let lh = label(painter, p, x, y, tr("Database", "Base"), Some(tr("optional", "facultatif")));
                label(painter, p, x + half + 11.0, y, tr("Schema", "Schéma"), Some(tr("optional", "facultatif")));
                let r = Rect::from_min_size(pos2(x, y + lh + 5.0), vec2(half, 29.0));
                changed |= text_field(ui, painter, p, r, "set-sf-database", &mut f.sf_database, "", true, live);
                changed |= text_field(ui, painter, p, r.translate(vec2(half + 11.0, 0.0)), "set-sf-schema", &mut f.sf_schema, "", true, live);
                y = r.bottom() + 18.0;
                group_title(painter, p, x, y, tr("Reading", "Lecture"));
                y += 11.0 * 1.45 + 11.0;
                label(painter, p, x, y, tr("DSS connections read directly", "Connexions DSS lues directement"), None);
                let r = Rect::from_min_size(pos2(x, y + LINE + 5.0), vec2(w, 29.0));
                changed |= text_field(ui, painter, p, r, "set-sf-connections", &mut f.sf_connections, "snowflake_prod, snowflake_rec", true, live);
                y = r.bottom() + 5.0;
                y += state_line(painter, p, x, y, w, &[(tr("Comma-separated.", "Séparées par des virgules.").into(), false)], Tone::Plain) + 11.0;
                label(painter, p, x, y, tr("Programmatic access token (PAT)", "Jeton d'accès programmatique (PAT)"), None);
                // `.sf-pair`: the token and its test, 6 px apart.
                let test_w = btn_width(painter, tr("Test", "Tester"), 9.0, false);
                let r = Rect::from_min_size(pos2(x, y + LINE + 5.0), vec2(w - 6.0 - test_w, 29.0));
                let hint = if f.sf_token.configured { DOTS } else { "" };
                changed |= secret_field(ui, painter, p, r, "set-sf-token", &mut f.sf_token, hint, live);
                let testing = f.sf_test.as_mut().is_some_and(|t| t.ready().is_none());
                let test_r = Rect::from_min_size(pos2(r.right() + 6.0, r.top()), vec2(test_w, 29.0));
                if button(ui, painter, p, test_r, ui.scope_id().with("set-sf-test"), tr("Test", "Tester"), Btn::Outline, live && !testing) {
                    let (s, u) = (server.clone(), Self::snowflake_form(&f));
                    f.sf_test = Some(Task::spawn(ui.ctx(), async move { s.test_snowflake(u).await }));
                }
                y = r.bottom() + 5.0;
                // `testSnowflake`: who Snowflake says the token is.
                let (line, tone) = match f.sf_test.as_mut().map(|t| t.ready()) {
                    Some(None) => (vec![(tr("Connecting…", "Connexion en cours…").into(), false)], Tone::Plain),
                    Some(Some(Ok(r))) => (
                        vec![(
                            {
                                let role = if r.role.is_empty() { "—" } else { &r.role };
                                let warehouse = if r.warehouse.is_empty() { tr("none", "aucun") } else { &r.warehouse };
                                tr(format!("Connected: {}, role {role}, warehouse {warehouse}.", r.user), format!("Connecté : {}, rôle {role}, entrepôt {warehouse}.", r.user))
                            },
                            false,
                        )],
                        Tone::Ok,
                    ),
                    Some(Some(Err((_, e)))) => (vec![(e.error.clone(), false)], Tone::Warn),
                    None => f.sf_token.state.clone(),
                };
                y += state_line(painter, p, x, y, w, &line, tone) + 4.0;
            }
            3 => {
                h3(painter, p, x, y, tr("Appearance", "Apparence"));
                y += LINE_SM;
                y += 13.0;
                inline_select(ui, painter, p, x, y, w, tr("Language", "Langue"), shown_of(&LANGUAGES, &f.language), &shown(&LANGUAGES), None, Menu::Language, &mut self.menu, live);
                y += 27.0;
                y += note(painter, p, x, y, w, tr("The language of the whole interface, from the save on.", "La langue de toute l'interface, dès l'enregistrement.")) + 13.0;
                inline_select(ui, painter, p, x, y, w, tr("Theme on opening", "Thème à l'ouverture"), shown_of(&THEMES, &f.theme), &shown(&THEMES), None, Menu::Theme, &mut self.menu, live);
                y += 27.0;
                y += note(painter, p, x, y, w, tr("The bar's button (or `T`) changes the open window's theme; this setting says which one it takes on opening.", "Le bouton de la barre (ou `T`) change le thème de la fenêtre ouverte ; ce réglage dit lequel elle prend en s'ouvrant.")) + 13.0;
                inline_select(ui, painter, p, x, y, w, tr("Column names", "Noms de colonnes"), shown_of(&NAME_CASES, &f.sql_names), &shown(&NAME_CASES), None, Menu::Names, &mut self.menu, live);
                y += 27.0;
                y += note(painter, p, x, y, w, tr("Wherever a column shows: schemas, rows, lineage, SQL console. Completion writes them this way, and tables too. A quoted name keeps its case, and what is sent to DSS stays the exact name.", "Partout où une colonne s'affiche : schémas, lignes, lineage, console SQL. La complétion les écrit ainsi, et les tables avec. Un nom entre guillemets garde sa casse, et ce qui est envoyé à DSS reste le nom exact.")) + 12.0;
                y -= 12.0 - 4.0;
            }
            4 => {
                h3(painter, p, x, y, tr("SQL editor", "Éditeur SQL"));
                y += LINE_SM + 13.0;
                inline_select(ui, painter, p, x, y, w, tr("Keywords on « Format »", "Mots-clés à « Formater »"), shown_of(&KEYWORD_CASES, &f.sql_keywords), &shown(&KEYWORD_CASES), Some(232.0), Menu::Keywords, &mut self.menu, live);
                y += 27.0;
                y += note(painter, p, x, y, w, tr("« Format » (or `Ctrl`+`Shift`+`F` in the editor) only does what is ticked here: nothing a database would read differently. Strings, quoted names, comments and variables stay as they are.", "« Formater » (ou `Ctrl`+`Maj`+`F` dans l'éditeur) ne fait que ce qui est coché ici : rien qu'une base lirait autrement. Les chaînes, les noms entre guillemets, les commentaires et les variables restent tels quels.")) + 12.0;
                for (k, r) in f.format.iter_mut().enumerate() {
                    let (h, ch) = rule_row(ui, painter, p, x, y, w, r, ("fmt", k), live);
                    y += h + 2.0;
                    changed |= ch;
                }
                y += -2.0 + 16.0;
                section_rule(painter, p, x, y, w);
                y += 1.0 + 16.0;
                // `SQL linter remarks`, with the bulk switches on its row.
                h3(painter, p, x, y + (20.0 - LINE_SM) / 2.0 + 0.58, tr("SQL linter remarks", "Remarques du linter SQL"));
                let (none, all) = (tr("Untick all", "Tout décocher"), tr("Tick all", "Tout cocher"));
                let none_w = kit::tiny_width(painter, p, none);
                let all_w = kit::tiny_width(painter, p, all);
                let none_r = Rect::from_min_size(pos2(x + w - none_w, y), vec2(none_w, 20.0));
                let all_r = Rect::from_min_size(pos2(none_r.left() - 2.0 - all_w, y), vec2(all_w, 20.0));
                for (r, label, on) in [(all_r, all, true), (none_r, none, false)] {
                    if live && kit::tiny(ui, painter, p, r, ui.scope_id().with(label), label, false) {
                        f.lint.iter_mut().for_each(|r| r.on = on);
                        changed = true;
                    }
                }
                y += 20.0 + 4.0;
                y += note(painter, p, x, y, w, tr("Underlined in the code while typing, for what runs but is probably not meant. An unticked rule underlines nothing any more, neither in the editor nor in the console.", "Soulignées dans le code pendant la frappe, pour ce qui s'exécute mais n'est probablement pas voulu. Une règle décochée ne souligne plus rien, ni dans l'éditeur ni dans la console.")) + 12.0;
                for (k, r) in f.lint.iter_mut().enumerate() {
                    let (h, ch) = rule_row(ui, painter, p, x, y, w, r, ("lint", k), live);
                    y += h + 2.0;
                    changed |= ch;
                }
                y += -2.0 + 4.0;
            }
            _ => {
                h3(painter, p, x, y, tr("Storage", "Stockage"));
                y += LINE_SM + 4.0;
                if let Some(h) = &self.held {
                    y = storage(painter, p, x, y, h) + 4.0;
                }
            }
        }
        // A select's choice lands here, as its `change` event.
        if let Some(choice) = self.choice.take() {
            changed = true;
            match choice {
                (Menu::Role(uid), i) => {
                    if let Some(c) = f.cards.iter_mut().find(|c| c.uid == uid) {
                        c.role = ROLES[i].into();
                    }
                }
                (Menu::Default, 0) => f.default.clear(),
                (Menu::Default, i) => f.default = f.cards.iter().map(|c| c.name.trim()).filter(|n| !n.is_empty()).nth(i - 1).unwrap_or("").into(),
                (Menu::Theme, i) => f.theme = THEMES[i].0.into(),
                (Menu::Language, i) => f.language = LANGUAGES[i].0.into(),
                (Menu::Names, i) => f.sql_names = NAME_CASES[i].0.into(),
                (Menu::Keywords, i) => f.sql_keywords = KEYWORD_CASES[i].0.into(),
            }
        }
        self.form = Some(f);
        if changed {
            self.changed();
        }
        y
    }

    /// The open select's options, under it; a choice is left for the pane.
    fn menu_ui(&mut self, ui: &mut Ui, p: &Palette, m: Menu) {
        let Some(f) = &self.form else { return };
        let (options, current): (Vec<String>, usize) = match m {
            Menu::Role(uid) => (ROLES.map(String::from).to_vec(), f.cards.iter().find(|c| c.uid == uid).map_or(0, |c| ROLES.iter().position(|r| *r == c.role).unwrap_or(0))),
            Menu::Default => {
                let names: Vec<String> = f.cards.iter().map(|c| c.name.trim().to_string()).filter(|n| !n.is_empty()).collect();
                let at = names.iter().position(|n| *n == f.default).map_or(0, |i| i + 1);
                (std::iter::once(tr("(first design instance)", "(première instance design)").to_string()).chain(names).collect(), at)
            }
            Menu::Theme => choices(&THEMES, &f.theme),
            Menu::Language => choices(&LANGUAGES, &f.language),
            Menu::Names => choices(&NAME_CASES, &f.sql_names),
            Menu::Keywords => choices(&KEYWORD_CASES, &f.sql_keywords),
        };
        let Some(at) = ui.data(|d| d.get_temp::<Rect>(ui.make_persistent_id(("set-select", m_key(m))))) else { return };
        let entries: Vec<kit::Entry> = options.iter().enumerate().map(|(i, o)| kit::Entry::item(if i == current { format!("✓ {o}") } else { o.clone() })).collect();
        match kit::menu(ui, p, ui.scope_id().with("set-menu"), pos2(at.left(), at.bottom() + 4.0), &entries) {
            Some(Some(i)) => {
                self.menu = None;
                if i != current {
                    self.choice = Some((m, i));
                }
            }
            Some(None) => self.menu = None,
            None => {}
        }
    }
}

/// A select's options and which of them `value` is.
fn choices(c: &[Choice], value: &str) -> (Vec<String>, usize) {
    (shown(c).into_iter().map(String::from).collect(), c.iter().position(|t| t.0 == value).unwrap_or(0))
}

fn m_key(m: Menu) -> (u8, u64) {
    match m {
        Menu::Role(uid) => (0, uid),
        Menu::Default => (1, 0),
        Menu::Theme => (2, 0),
        Menu::Names => (3, 0),
        Menu::Keywords => (4, 0),
        Menu::Language => (5, 0),
    }
}

fn tone_color(p: &Palette, t: Tone) -> Color32 {
    match t {
        Tone::Plain => p.text_faint,
        Tone::Warn => p.warn,
        Tone::Ok => p.ok,
        Tone::Error => p.danger,
    }
}

/// What a confirmation says, as the page's `confirm()` asks it.
fn what_said(what: Confirm, f: Option<&Form>) -> String {
    match what {
        Confirm::Close => tr("Unsaved changes will be lost. Close anyway?", "Des modifications non enregistrées seront perdues. Fermer quand même ?").into(),
        Confirm::Remove(uid) => {
            let name = f.and_then(|f| f.cards.iter().find(|c| c.uid == uid)).map(|c| c.name.trim()).filter(|n| !n.is_empty()).unwrap_or(tr("this instance", "cette instance"));
            tr(format!("Remove {name}? Its API key will be deleted from the keychain on save."), format!("Retirer {name} ? Sa clé d'API sera supprimée du trousseau à l'enregistrement."))
        }
    }
}

/// The page asks with the browser's `confirm()`, which has no style of its
/// own to follow: a `.leave-card` in its place, rising as a sheet does.
/// Answers the choice once made.
fn confirm(ui: &mut Ui, p: &Palette, full: Rect, text: String, since: f64) -> Option<bool> {
    let w = 480.0f32.min(full.width() - 48.0);
    let mut job = egui::text::LayoutJob::single_section(kit::unbreakable(&text), egui::TextFormat { font_id: sans(13.0, 400), color: p.text_dim, line_height: Some(13.0 * 1.55), ..Default::default() });
    job.wrap.max_width = w - 2.0 - 32.0;
    let painter = ui.painter().clone();
    let note = painter.layout_job(job);
    let foot_h = 11.0 + 29.0 + 11.0;
    let h = 1.0 + 16.0 + note.size().y + 16.0 + 1.0 + foot_h + 1.0;
    let rise = kit::ease_morph((since as f32 / kit::DUR_MORPH).clamp(0.0, 1.0));
    if since < kit::DUR_MORPH as f64 {
        ui.ctx().request_repaint();
    }
    let card = Rect::from_center_size(full.center() - vec2(0.0, 10.0 * (1.0 - rise)), vec2(w, h));
    let _ = ui.allocate_rect(full, Sense::click());
    let mut painter = painter;
    painter.rect_filled(full, 0.0, kit::scrim(p).gamma_multiply(rise));
    painter.multiply_opacity(rise);
    painter.rect_filled(card, kit::RADIUS_LG, p.bg_elevated);
    painter.galley(pos2(card.left() + 17.0, card.top() + 17.0), note, p.text_dim);
    let foot = Rect::from_min_max(pos2(card.left() + 1.0, card.bottom() - 1.0 - foot_h), card.max - vec2(1.0, 1.0));
    painter.rect_filled(foot, CornerRadius { nw: 0, ne: 0, sw: kit::RADIUS_LG as u8 - 1, se: kit::RADIUS_LG as u8 - 1 }, p.bg_panel);
    painter.hline(card.x_range(), foot.top() - 0.5, Stroke::new(1.0, p.border));
    painter.rect_stroke(card, kit::RADIUS_LG, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
    let ok_w = btn_width(&painter, "OK", 13.0, true);
    let ok_r = Rect::from_min_size(pos2(foot.right() - 13.0 - ok_w, foot.center().y - 14.5), vec2(ok_w, 29.0));
    let no_w = btn_width(&painter, tr("Cancel", "Annuler"), 13.0, false);
    let no_r = Rect::from_min_size(pos2(ok_r.left() - 8.0 - no_w, ok_r.top()), vec2(no_w, 29.0));
    if button(ui, &painter, p, ok_r, ui.scope_id().with("confirm-ok"), "OK", Btn::Primary, true) || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        return Some(true);
    }
    button(ui, &painter, p, no_r, ui.scope_id().with("confirm-no"), tr("Cancel", "Annuler"), Btn::Quiet, true).then_some(false)
}

/// `.instance-card`: the name, the URL, the role and ×; the key and its
/// test; the declared variables; the TLS switch. Answers where it ends,
/// whether a field changed and whether × was pressed.
#[allow(clippy::too_many_arguments)]
fn card_ui(ui: &mut Ui, server: &Server, painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, c: &mut Card, menu: &mut Option<Menu>, live: bool, focus: bool) -> (f32, bool, bool) {
    let (ix, iw) = (x + 2.0 + 11.0, w - 2.0 - 1.0 - 22.0);
    let ground = painter.add(egui::Shape::Noop);
    let band = painter.add(egui::Shape::Noop);
    let mut changed = false;
    let mut iy = y + 1.0 + 11.0;
    // The head: `1fr 1.6fr auto auto`, 8 px apart.
    let role_w = ROLES.iter().map(|r| painter.layout_no_wrap(r.to_string(), sans(13.0, 400), p.text).size().x).fold(0.0, f32::max) + 9.0 + 22.0 + 2.0;
    let free = iw - role_w - 24.0 - 3.0 * 8.0;
    let name_r = Rect::from_min_size(pos2(ix, iy), vec2(free / 2.6, 29.0));
    let url_r = Rect::from_min_size(pos2(name_r.right() + 8.0, iy), vec2(free * 1.6 / 2.6, 29.0));
    let role_r = Rect::from_min_size(pos2(url_r.right() + 8.0, iy), vec2(role_w, 29.0));
    let x_r = Rect::from_min_size(pos2(role_r.right() + 8.0, iy + 2.5), vec2(24.0, 24.0));
    let name_id = ui.make_persistent_id(("set-name", c.uid));
    if focus {
        ui.memory_mut(|m| m.request_focus(name_id));
    }
    changed |= kit::input(ui, painter, p, name_r, name_id, &mut c.name, "dev", sans(13.0, 400), vec2(10.0, 0.0), live, None).changed();
    changed |= kit::input(ui, painter, p, url_r, ui.make_persistent_id(("set-url", c.uid)), &mut c.url, "https://dss-dev.example.com", sans(13.0, 400), vec2(10.0, 0.0), live, None).changed();
    if select(ui, painter, p, role_r, Menu::Role(c.uid), &c.role).clicked() && live {
        *menu = Some(Menu::Role(c.uid));
    }
    let removed = icon_button(ui, painter, p, x_r, ui.make_persistent_id(("set-remove", c.uid)), Glyph::Times) && live;
    iy += 29.0 + 11.0;

    // `API key`, with Test beside it.
    label(painter, p, ix, iy, tr("API key", "Clé d'API"), None);
    iy += LINE + 5.0;
    let test_w = btn_width(painter, tr("Test", "Tester"), 9.0, false);
    let testing = c.test.as_mut().is_some_and(|t| t.ready().is_none());
    let key_r = Rect::from_min_size(pos2(ix, iy), vec2(iw - 8.0 - test_w, 29.0));
    let hint = if c.key.configured { DOTS } else { "dkuapi-…" };
    changed |= secret_field(ui, painter, p, key_r, &format!("set-key-{}", c.uid), &mut c.key, hint, live);
    let test_r = Rect::from_min_size(pos2(key_r.right() + 8.0, iy), vec2(test_w, 29.0));
    if button(ui, painter, p, test_r, ui.make_persistent_id(("set-test", c.uid)), if testing { "…" } else { tr("Test", "Tester") }, Btn::Boxed, live && !testing) {
        // The form's values, not the saved ones: a URL is checked before
        // it is kept.
        let u = InstanceUpdate { name: c.name.trim().into(), url: c.url.trim().into(), role: c.role.clone(), insecure_skip_verify: c.insecure, api_key: c.key.sent(), variables: None };
        let s = server.clone();
        c.test = Some(Task::spawn(ui.ctx(), async move { s.test_instance(u).await }));
    }
    iy += 29.0 + 5.0;
    let (line, tone) = match c.test.as_mut().map(|t| t.ready()) {
        Some(None) => (vec![(tr("Connecting…", "Connexion en cours…").to_string(), false)], Tone::Plain),
        Some(Some(r)) => {
            let timing = if r.latency_ms > 0 { format!(" ({} ms)", r.latency_ms) } else { String::new() };
            let hint = if r.hint.is_empty() { String::new() } else { format!(" {}", r.hint) };
            (vec![(format!("{}{timing}{hint}", r.message), false)], if r.ok { Tone::Ok } else { Tone::Warn })
        }
        None => c.key.state.clone(),
    };
    iy += state_line(painter, p, ix, iy, iw, &line, tone) + 11.0;

    // `Declared instance variables`: two lines of mono at --fs-sm.
    label(painter, p, ix, iy, tr("Declared instance variables", "Variables d'instance déclarées"), None);
    iy += LINE + 5.0;
    let vars_r = Rect::from_min_size(pos2(ix, iy), vec2(iw, 55.0));
    changed |= kit::input(ui, painter, p, vars_r, ui.make_persistent_id(("set-vars", c.uid)), &mut c.vars, "snowflake_env = DEV", mono(13.0, 400), vec2(10.0, 8.0), live, Some(13.0 * 1.5)).changed();
    iy += 55.0 + 5.0;
    let vars_note = [
        (tr("One per line, ", "Une par ligne, ").to_string(), false),
        (tr("name = value", "nom = valeur").to_string(), true),
        (tr(". For what the key cannot read (reserved to administrators). Never written to DSS.", ". Pour ce que la clé ne peut pas lire (réservé aux administrateurs). Jamais écrit dans DSS.").to_string(), false),
    ];
    iy += state_line(painter, p, ix, iy, iw, &vars_note, Tone::Plain) + 11.0;
    changed |= check_row(ui, painter, p, ix, iy, ("insecure", c.uid), tr("Skip TLS certificate verification", "Ignorer la vérification du certificat TLS"), &mut c.insecure, live);
    iy += LINE;
    let bottom = iy + 11.0 + 1.0;

    // Under what was drawn over it, in the places kept at the start: the
    // card's ground and edge, the role's colour down the left (`data-role`).
    let r = Rect::from_min_max(pos2(x, y), pos2(x + w, bottom));
    painter.set(ground, egui::Shape::Vec(vec![egui::Shape::rect_filled(r, kit::RADIUS, p.bg_panel), egui::Shape::rect_stroke(r, kit::RADIUS, Stroke::new(1.0, p.border), egui::StrokeKind::Inside)]));
    let tint = match c.role.as_str() {
        "automation" => Some(p.warn),
        "design" => Some(p.ok),
        _ => None,
    };
    if let Some(t) = tint {
        let side = painter.with_clip_rect(Rect::from_min_max(r.min, pos2(r.left() + kit::RADIUS, r.bottom())).intersect(painter.clip_rect()));
        let inner = Rect::from_min_max(pos2(r.left() + 2.0, r.top() + 1.0), pos2(r.right() - 1.0, r.bottom() - 1.0));
        side.set(band, egui::Shape::Vec(vec![egui::Shape::rect_filled(r, kit::RADIUS, t), egui::Shape::rect_filled(inner, CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, p.bg_panel)]));
    }
    (bottom, changed, removed)
}

/// `.storage`: where the settings and the secrets live, and how well the
/// secrets are kept.
fn storage(painter: &egui::Painter, p: &Palette, x: f32, y: f32, h: &SettingsResponse) -> f32 {
    let s = &h.storage;
    // `.storage` also sizes the removal panel, later in app.css: the box
    // takes its 560 px.
    let w = 560.0;
    let (ix, iw) = (x + 1.0 + 11.0, w - 2.0 - 22.0);
    let mut iy = y + 1.0 + 11.0;
    let ground = painter.add(egui::Shape::Noop);
    let dd = |painter: &egui::Painter, iy: f32, text: &str| {
        let g = super::sample::wrapped(painter, text.into(), mono(11.0, 400), p.text_dim, iw - 92.0 - 9.0, 11.0 * 1.45);
        let h = g.size().y;
        painter.galley(pos2(ix + 92.0 + 9.0, iy), g, p.text_dim);
        h
    };
    let dt = |iy: f32, text: &str, line: f32| painter.text(pos2(ix, iy + line / 2.0), Align2::LEFT_CENTER, text, sans(12.0, 400), p.text_faint);
    let rows = [("Configuration", &s.config_path), ("Secrets", &s.secrets_path)];
    let mut paint = vec![];
    for (name, path) in rows {
        let hgt = dd(painter, iy, path);
        paint.push((iy, name, hgt));
        iy += hgt + 7.0;
    }
    for (ry, name, _) in &paint {
        dt(*ry, name, LINE);
    }
    dt(iy, "Protection", 18.0);
    let (word, tone) = if s.encrypted { (tr("encrypted", "chiffré"), p.ok) } else { (tr("not encrypted", "non chiffré"), p.warn) };
    let tag = format!("{word} · {}", s.scheme);
    let g = painter.layout_no_wrap(tag, mono(11.0, 500), tone);
    let tag_r = Rect::from_min_size(pos2(ix + 92.0 + 9.0, iy), vec2(7.0 + 5.0 + 5.0 + g.size().x + 7.0, 18.0));
    painter.rect_filled(tag_r, 4.0, p.bg_active);
    painter.circle_filled(pos2(tag_r.left() + 7.0 + 2.5, tag_r.center().y), 2.5, tone);
    painter.galley(pos2(tag_r.left() + 7.0 + 5.0 + 5.0, tag_r.center().y - g.size().y / 2.0), g, tone);
    iy += 18.0 + 7.0;
    painter.hline(ix..=ix + iw, iy + 0.5, Stroke::new(1.0, p.border));
    iy += 1.0 + 7.0;
    let color = if s.encrypted { p.text_dim } else { p.warn };
    let g = para(painter, &[(s.detail.as_str(), sans(12.0, 400), color)], iw, 18.0);
    let nh = g.size().y;
    painter.galley(pos2(ix, iy), g, color);
    iy += nh;
    let bottom = iy + 11.0 + 1.0;
    let r = Rect::from_min_max(pos2(x, y), pos2(x + w, bottom));
    painter.set(ground, egui::epaint::RectShape::new(r, kit::RADIUS, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside));
    bottom
}

/// `.sheet-section h3`.
fn h3(painter: &egui::Painter, p: &Palette, x: f32, y: f32, text: &str) {
    let job = egui::text::LayoutJob::single_section(text.into(), egui::TextFormat { font_id: sans(13.0, 550), color: p.text, extra_letter_spacing: kit::TRACK, ..Default::default() });
    let g = painter.layout_job(job);
    painter.galley(pos2(x, y + LINE_SM / 2.0 - g.size().y / 2.0), g, p.text);
}

/// The rule between two `.sheet-section`s.
fn section_rule(painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32) {
    painter.hline(x..=x + w, y + 0.5, Stroke::new(1.0, p.border));
}

/// `.field-group-title`: small capitals, 0.06em apart.
fn group_title(painter: &egui::Painter, p: &Palette, x: f32, y: f32, text: &str) {
    let job = egui::text::LayoutJob::single_section(text.to_uppercase(), egui::TextFormat { font_id: sans(11.0, 550), color: p.text_faint, extra_letter_spacing: 11.0 * 0.06, ..Default::default() });
    let g = painter.layout_job(job);
    painter.galley(pos2(x, y + 11.0 * 1.45 / 2.0 - g.size().y / 2.0), g, p.text_faint);
}

/// `.field-label`, and its `.field-req` chip; answers the line's height.
fn label(painter: &egui::Painter, p: &Palette, x: f32, y: f32, text: &str, req: Option<&str>) -> f32 {
    let line = if req.is_some() { 11.0 * 1.45 + 2.0 } else { LINE };
    let g = painter.layout_no_wrap(text.into(), sans(12.0, 450), p.text_dim);
    let tw = g.size().x;
    painter.galley(pos2(x, y + line / 2.0 - g.size().y / 2.0), g, p.text_dim);
    if let Some(req) = req {
        let g = painter.layout_no_wrap(req.into(), mono(11.0, 400), p.text_faint);
        let r = Rect::from_min_size(pos2(x + tw + 6.0, y), vec2(4.0 + g.size().x + 4.0 + 2.0, line));
        painter.rect_stroke(r, 3.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        painter.galley(pos2(r.left() + 5.0, r.center().y - g.size().y / 2.0), g, p.text_faint);
    }
    line
}

/// Words laid out in `w`, `line` apart, French punctuation held to its
/// word and the body's tracking.
fn para(painter: &egui::Painter, spans: &[(&str, egui::FontId, Color32)], w: f32, line: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    for (text, font, color) in spans {
        job.append(&kit::unbreakable(text), 0.0, egui::TextFormat { font_id: font.clone(), color: *color, line_height: Some(line), extra_letter_spacing: kit::TRACK, valign: egui::Align::Center, ..Default::default() });
    }
    job.wrap.max_width = w;
    painter.layout_job(job)
}

/// `.sheet-note`, written with `*em*` and `` `kbd` ``; answers its height.
fn note(painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, src: &str) -> f32 {
    let mut spans = vec![];
    let (mut em, mut kbd) = (false, false);
    let mut word = String::new();
    let mut flush = |word: &mut String, em: bool, kbd: bool| {
        if !word.is_empty() {
            let span = match (em, kbd) {
                (true, _) => (sans(12.0, 500), p.text_dim),
                (_, true) => (mono(12.0, 400), p.text_faint),
                _ => (sans(12.0, 400), p.text_faint),
            };
            spans.push((std::mem::take(word), span.0, span.1));
        }
    };
    for ch in src.chars() {
        match ch {
            '*' => {
                flush(&mut word, em, kbd);
                em = !em;
            }
            '`' => {
                flush(&mut word, em, kbd);
                kbd = !kbd;
            }
            c => word.push(c),
        }
    }
    flush(&mut word, em, kbd);
    let spans: Vec<(&str, egui::FontId, Color32)> = spans.iter().map(|(t, f, c)| (t.as_str(), f.clone(), *c)).collect();
    let g = para(painter, &spans, w, 18.0);
    let h = g.size().y;
    painter.galley(pos2(x, y), g, p.text_faint);
    h
}

/// `.field-state`: in the tone's colour, its code at --fs-2xs in mono;
/// answers its height.
fn state_line(painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, line: &[(String, bool)], tone: Tone) -> f32 {
    let color = tone_color(p, tone);
    let spans: Vec<(&str, egui::FontId, Color32)> = line.iter().map(|(t, code)| if *code { (t.as_str(), mono(11.0, 400), p.text_dim) } else { (t.as_str(), sans(12.0, 400), color) }).collect();
    let g = para(painter, &spans, w, LINE);
    let h = g.size().y;
    painter.galley(pos2(x, y), g, color);
    h
}

/// `.input` (`.mono` when `mono`), one line; answers whether it changed.
#[allow(clippy::too_many_arguments)]
fn text_field(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: &str, text: &mut String, hint: &str, is_mono: bool, live: bool) -> bool {
    let font = if is_mono { mono(12.0, 400) } else { sans(13.0, 400) };
    kit::input(ui, painter, p, r, ui.make_persistent_id(id), text, hint, font, vec2(10.0, 0.0), live, None).changed()
}

/// A secret's field: dots for its words, disabled while an export
/// overrides it; a change marks it touched.
#[allow(clippy::too_many_arguments)]
fn secret_field(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: &str, s: &mut Secret, hint: &str, live: bool) -> bool {
    let changed = kit::secret(ui, painter, p, r, ui.make_persistent_id(id), &mut s.text, hint, mono(12.0, 400), vec2(10.0, 0.0), live && !s.from_env).changed();
    s.touched |= changed;
    changed
}

/// `.select`, its value and the caret drawn on its wrapper; where it is is
/// kept for its list.
fn select(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, m: Menu, text: &str) -> egui::Response {
    let id = ui.make_persistent_id(("set-select", m_key(m)));
    ui.data_mut(|d| d.insert_temp(id, r));
    let resp = ui.interact(r, id, Sense::click());
    let hover = kit::fade(ui, id.with("hover"), resp.hovered());
    painter.rect(r, kit::RADIUS_SM, kit::mix(p.bg_elevated, p.bg_hover, hover), Stroke::new(1.0, kit::mix(p.border, p.border_strong, hover)), egui::StrokeKind::Inside);
    painter.text(pos2(r.left() + 1.0 + 9.0, r.center().y), Align2::LEFT_CENTER, text, sans(13.0, 400), p.text);
    // A 7 px square's right and bottom borders, turned 45°.
    let c = pos2(r.right() - 8.0 - 3.5, r.center().y - 0.5);
    painter.line(vec![c + vec2(-4.49, -0.46), c + vec2(0.0, 4.03), c + vec2(4.49, -0.46)], Stroke::new(1.3, p.text_faint));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// `.field-inline`: the label left, the select right, as wide as its
/// widest option unless `fixed`.
#[allow(clippy::too_many_arguments)]
fn inline_select(ui: &mut Ui, painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, text: &str, shown: &str, options: &[&str], fixed: Option<f32>, m: Menu, menu: &mut Option<Menu>, live: bool) {
    label(painter, p, x, y + (27.0 - LINE) / 2.0, text, None);
    let sw = fixed.unwrap_or_else(|| options.iter().map(|o| painter.layout_no_wrap(o.to_string(), sans(13.0, 400), p.text).size().x + kit::TRACK * o.chars().count() as f32).fold(0.0, f32::max) + 9.0 + 22.0 + 2.0);
    let r = Rect::from_min_size(pos2(x + w - sw, y), vec2(sw, 27.0));
    if select(ui, painter, p, r, m, shown).clicked() && live {
        *menu = if *menu == Some(m) { None } else { Some(m) };
    }
}

/// `.check`: the box and its words, the whole row a click; answers a change.
#[allow(clippy::too_many_arguments)]
fn check_row(ui: &mut Ui, painter: &egui::Painter, p: &Palette, x: f32, y: f32, key: (&str, u64), text: &str, on: &mut bool, live: bool) -> bool {
    let g = painter.layout_no_wrap(text.into(), sans(12.0, 400), p.text_dim);
    let r = Rect::from_min_size(pos2(x, y), vec2(13.0 + 7.0 + g.size().x, LINE));
    kit::check(painter, p, Rect::from_min_size(pos2(x, y + (LINE - 13.0) / 2.0), vec2(13.0, 13.0)), *on);
    painter.galley(pos2(x + 20.0, y + LINE / 2.0 - g.size().y / 2.0), g, p.text_dim);
    let resp = ui.interact(r, ui.scope_id().with(key), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() && live {
        *on = !*on;
        return true;
    }
    false
}

/// `.rule`: the box on the first line, the title and its badge, what the
/// rule reads under it; answers its height and a change.
#[allow(clippy::too_many_arguments)]
fn rule_row(ui: &mut Ui, painter: &egui::Painter, p: &Palette, x: f32, y: f32, w: f32, r: &mut Rule, key: (&str, usize), live: bool) -> (f32, bool) {
    let tx = x + 13.0 + 9.0;
    let tw = w - 13.0 - 9.0;
    let detail = format!("{}{}", r.detail, if r.recipe { tr(" Scripts only, not in the console.", " Scripts seulement, pas dans la console.") } else { "" });
    let g = para(painter, &[(detail.as_str(), sans(12.0, 400), p.text_faint)], tw, 18.0);
    let h = 6.0 + LINE + 2.0 + g.size().y + 6.0;
    let row = Rect::from_min_size(pos2(x - 7.0, y), vec2(w + 14.0, h));
    let resp = ui.interact(row, ui.scope_id().with(key), Sense::click());
    if resp.hovered() {
        painter.rect_filled(row, 6.0, p.bg_hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    kit::check(painter, p, Rect::from_min_size(pos2(x, y + 6.0 + 2.0), vec2(13.0, 13.0)), r.on);
    let title = para(painter, &[(r.title, sans(12.0, 400), p.text)], tw, LINE);
    let title_w = title.size().x;
    painter.galley(pos2(tx, y + 6.0), title, p.text);
    // `likely error` in the warning's dot, `to weigh` in the faint one.
    let badge = match r.level {
        "warn" => Some((tr("likely error", "erreur probable"), p.warn)),
        "" => None,
        _ => Some((tr("to weigh", "à peser"), p.text_faint)),
    };
    if let Some((word, dot)) = badge {
        let job = egui::text::LayoutJob::single_section(word.into(), egui::TextFormat { font_id: sans(11.0, 500), color: p.text_dim, extra_letter_spacing: 0.11, ..Default::default() });
        let bg = painter.layout_job(job);
        let br = Rect::from_min_size(pos2(tx + title_w + 6.0, y + 6.0 + (LINE - 16.0) / 2.0), vec2(6.0 + 6.0 + 5.0 + bg.size().x + 6.0, 16.0));
        painter.rect_filled(br, 4.0, p.bg_active);
        painter.circle_filled(pos2(br.left() + 9.0, br.center().y), 3.0, dot);
        painter.galley(pos2(br.left() + 17.0, br.center().y - bg.size().y / 2.0), bg, p.text_dim);
    }
    painter.galley(pos2(tx, y + 6.0 + LINE + 2.0), g, p.text_faint);
    if resp.clicked() && live {
        r.on = !r.on;
        return (h, true);
    }
    (h, false)
}

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    /// `.btn.btn-quiet`.
    Quiet,
    /// `.instance-key-row .btn`: the border's colour.
    Boxed,
    /// `.btn-outline`.
    Outline,
    /// `.btn-primary`.
    Primary,
}

/// A `.btn`'s width for `label`, `pad` either side of it and a 1 px border.
fn btn_width(painter: &egui::Painter, label: &str, pad: f32, primary: bool) -> f32 {
    painter.layout_no_wrap(label.into(), sans(13.0, if primary { 500 } else { 450 }), Color32::WHITE).size().x + 2.0 * pad + 2.0
}

/// A `.btn` in `r`, its hover coming in over --dur; answers a click.
#[allow(clippy::too_many_arguments)]
fn button(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, label: &str, kind: Btn, enabled: bool) -> bool {
    let resp = ui.interact(r, id, if enabled { Sense::click() } else { Sense::hover() });
    let h = kit::fade(ui, id.with("hover"), enabled && resp.hovered());
    let (bg, fg, edge) = match kind {
        Btn::Primary => (kit::mix(p.accent, kit::accent_hover(p), h), Color32::WHITE, None),
        Btn::Quiet => (p.bg_hover.gamma_multiply(h), kit::mix(p.text_dim, p.text, h), None),
        Btn::Boxed => (p.bg_hover.gamma_multiply(h), kit::mix(p.text_dim, p.text, h), Some(p.border)),
        Btn::Outline => (p.bg_hover.gamma_multiply(h), kit::mix(p.text_dim, p.text, h), Some(kit::mix(p.border_strong, p.text_faint, h))),
    };
    painter.rect_filled(r, kit::RADIUS_SM, bg);
    if let Some(e) = edge {
        painter.rect_stroke(r, kit::RADIUS_SM, Stroke::new(1.0, e), egui::StrokeKind::Inside);
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    painter.text(r.center(), Align2::CENTER_CENTER, label, sans(13.0, if kind == Btn::Primary { 500 } else { 450 }), fg);
    enabled && resp.clicked()
}

#[derive(Clone, Copy)]
enum Glyph {
    /// The head's: two strokes of 1.4 in 12 px.
    Cross,
    /// A card's: « × » at --fs-md.
    Times,
}

/// `.btn-icon`: 24 px, its ground and ink coming in over --dur.
fn icon_button(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, glyph: Glyph) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let h = kit::fade(ui, id.with("hover"), resp.hovered());
    painter.rect_filled(r, kit::RADIUS_SM, p.bg_hover.gamma_multiply(h));
    let ink = kit::mix(p.text_dim, p.text, h);
    match glyph {
        Glyph::Cross => {
            let c = r.center();
            let s = Stroke::new(1.4, ink);
            painter.line_segment([c + vec2(-3.0, -3.0), c + vec2(3.0, 3.0)], s);
            painter.line_segment([c + vec2(3.0, -3.0), c + vec2(-3.0, 3.0)], s);
        }
        Glyph::Times => {
            painter.text(r.center(), Align2::CENTER_CENTER, "×", sans(14.0, 400), ink);
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}
