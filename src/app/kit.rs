//! The page's controls, drawn as app.css draws them: islands, quiet buttons,
//! the select, the dock's boxes, and the page's own SVG icons. Sizes and
//! colours are app.css's; a change there is a change here.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Response, Sense, Shadow, Stroke, Ui, Vec2, pos2, vec2};

use super::theme::{Palette, mono, sans};

/// `--island-h`, `--radius-lg`, `--radius-sm`, `--radius`.
pub const ISLAND_H: f32 = 35.0;
pub const RADIUS_LG: f32 = 10.0;
pub const RADIUS_SM: f32 = 5.0;
pub const RADIUS: f32 = 7.0;
/// `--topbar-h`: the band the islands float in, and the window moves from.
pub const TOPBAR_H: f32 = 47.0;

/// `--dur`: what the page's hovers, toggles and small entrances take.
pub const DUR: f32 = 0.13;
/// The body's `letter-spacing: -0.006em`, inherited by all its text as the
/// length it is at 13 px: what decides where a long line wraps.
pub const TRACK: f32 = -0.006 * 13.0;
/// `--dur-morph`: what the seat takes to change shape.
pub const DUR_MORPH: f32 = 0.42;

/// `prefers-reduced-motion: reduce`: the system asks for less movement. The
/// page then sets every transition to 1 ms, skips its morphs and the theme's
/// circle, and lets the flow cut where it would travel; so does the window,
/// wherever it does what the page does there.
static STILL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn still() -> bool {
    STILL.load(std::sync::atomic::Ordering::Relaxed)
}

/// Reads the system's setting again, off the frame: it asks another program
/// on macOS and Linux. `LEGATO_REDUCED_MOTION` (1 or 0) overrides it, for the
/// captures.
pub fn read_still() {
    std::thread::spawn(|| STILL.store(reduced_motion(), std::sync::atomic::Ordering::Relaxed));
}

fn reduced_motion() -> bool {
    if let Ok(v) = std::env::var("LEGATO_REDUCED_MOTION") {
        return v == "1";
    }
    let said = |cmd: &str, args: &[&str]| std::process::Command::new(cmd).args(args).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    if cfg!(target_os = "macos") {
        // The key is absent until the switch was touched once.
        said("defaults", &["read", "com.apple.universalaccess", "reduceMotion"]).is_some_and(|v| v == "1")
    } else if cfg!(windows) {
        windows_still()
    } else {
        // GNOME's switch, which GTK reads for the same media query; other
        // desktops are not read.
        said("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"]).is_some_and(|v| v == "false")
    }
}

/// « Show animations in Windows » off. Not compiled on this machine.
#[cfg(windows)]
fn windows_still() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on: i32 = 1;
    // SAFETY: the call writes one BOOL into `on`, which outlives it.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    ok != 0 && on == 0
}

#[cfg(not(windows))]
fn windows_still() -> bool {
    false
}

/// A CSS `cubic-bezier()`: the curve's height where its x is `t`, the x
/// found by halving.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    let at = |s: f32, a: f32, b: f32| 3.0 * (1.0 - s).powi(2) * s * a + 3.0 * (1.0 - s) * s * s * b + s.powi(3);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if at(mid, x1, x2) < t.clamp(0.0, 1.0) { lo = mid } else { hi = mid }
    }
    at((lo + hi) / 2.0, y1, y2)
}

/// `--ease`.
pub fn ease(t: f32) -> f32 {
    bezier(0.4, 0.0, 0.2, 1.0, t)
}

/// flow.js's `easeInOut`: slow at both ends, for the camera and the cards.
pub fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// `--ease-morph`: the spring app.css writes as `linear()`, point for point.
pub fn ease_morph(t: f32) -> f32 {
    const PTS: [f32; 33] = [
        0.0, 0.023, 0.079, 0.154, 0.237, 0.322, 0.404, 0.481, 0.552, 0.616, 0.672, 0.722, 0.765, 0.802, 0.834, 0.861, 0.884, 0.903, 0.92, 0.933, 0.945, 0.954, 0.962, 0.969, 0.975, 0.979,
        0.983, 0.986, 0.988, 0.991, 0.992, 0.994, 1.0,
    ];
    let x = t.clamp(0.0, 1.0) * 32.0;
    let i = (x as usize).min(31);
    PTS[i] + (PTS[i + 1] - PTS[i]) * (x - i as f32)
}

/// A `transition: … var(--dur) var(--ease)` on one state of `id`: how far it
/// has come towards `on`, from 0 to 1.
pub fn fade(ui: &Ui, id: egui::Id, on: bool) -> f32 {
    ui.ctx().animate_bool_with_time_and_easing(id, on, dur(), ease)
}

/// What a `transition: … var(--dur)` takes: --dur, or 1 ms under reduced
/// motion (app.css's `* { transition-duration: 1ms }`).
pub fn dur() -> f32 {
    if still() { 0.001 } else { DUR }
}

/// `fade` on the pointer over `resp`: the `:hover` of a control whose
/// ground and ink have a --dur transition.
pub fn hover(ui: &Ui, resp: &Response) -> f32 {
    fade(ui, resp.id.with("hover"), resp.hovered())
}

/// What the frame has painted so far, every layer in the order they
/// composite, to be painted again under the screen that replaces it while
/// that one fades in. Left out: pictures in textures of the window's own
/// (glass, blurs), which may be gone by then.
pub fn frame_picture(ctx: &egui::Context) -> Vec<egui::epaint::ClippedShape> {
    let mut order: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
    order.sort_by_key(|l| l.order);
    // Read ahead: the context is locked while the shapes are.
    let moved: Vec<_> = order.iter().map(|&id| ctx.layer_transform_to_global(id)).collect();
    ctx.graphics(|g| {
        let mut shapes = Vec::new();
        for (&id, t) in order.iter().zip(&moved) {
            for c in g.get(id).into_iter().flat_map(|list| list.all_entries()) {
                // Neither textures of ours nor GPU callbacks (the corners).
                if !matches!(c.shape.texture_id(), egui::TextureId::User(_)) && !matches!(c.shape, egui::Shape::Callback(_)) {
                    let mut c = c.clone();
                    if let Some(t) = t {
                        c.transform(*t);
                    }
                    shapes.push(c);
                }
            }
        }
        shapes
    })
}

/// Frames an animation that opens a panel waits before its clock runs.
pub const SETTLE: u8 = 2;

/// Whether the clock of an animation started on a frame slow to draw — a
/// panel laid out for the first time, ~20 ms — is to be set again now, as if
/// this frame came 1/60 s after the start: the slow frame stays the first
/// picture instead of the next one jumping ahead, as a browser starts a
/// transition once its pictures are taken. `wait` starts at `SETTLE`.
pub fn settle(wait: &mut u8) -> bool {
    let again = *wait == 1;
    *wait = wait.saturating_sub(1);
    again
}

/// An `animation` that starts at `since` and lasts `dur`, `delay` after: how
/// far it has come, eased; a repaint is asked for until it is done.
pub fn progress(ui: &Ui, now: f64, since: f64, delay: f32, dur: f32, curve: fn(f32) -> f32) -> f32 {
    let t = ((now - since) as f32 - delay) / dur;
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    curve(t.clamp(0.0, 1.0))
}

/// A colour on its way from `a` to `b`, as a transition mixes them.
pub fn mix_f(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

/// `.input`: a field on the panel's ground, its border going to the
/// hover's and then the focus's over --dur, its words `pad` in from its
/// edges (the border included). Disabled,
/// its words are faint and nothing changes under the pointer. Several lines
/// are written `line` apart, as `line-height` has them.
#[allow(clippy::too_many_arguments)]
pub fn input(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &mut String, hint: &str, font: egui::FontId, pad: Vec2, enabled: bool, line: Option<f32>) -> Response {
    field(ui, painter, p, r, id, text, hint, font, pad, enabled, line, false)
}

/// `input[type=password]`: one line, its words shown as dots.
#[allow(clippy::too_many_arguments)]
pub fn secret(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &mut String, hint: &str, font: egui::FontId, pad: Vec2, enabled: bool) -> Response {
    field(ui, painter, p, r, id, text, hint, font, pad, enabled, None, true)
}

#[allow(clippy::too_many_arguments)]
fn field(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &mut String, hint: &str, font: egui::FontId, pad: Vec2, enabled: bool, line: Option<f32>, password: bool) -> Response {
    let hovered = fade(ui, id.with("hover"), enabled && ui.rect_contains_pointer(r));
    let focused = fade(ui, id.with("focus"), ui.memory(|m| m.has_focus(id)));
    let edge = mix(mix(p.border, p.border_strong, hovered), p.accent, focused);
    painter.rect(r, RADIUS_SM, p.bg_panel, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let color = if enabled { p.text } else { p.text_faint };
    let hint = egui::RichText::new(hint).color(p.text_faint).font(font.clone());
    let inner = r.shrink2(pad);
    let f = font.clone();
    let mut layouter = move |ui: &Ui, t: &dyn egui::TextBuffer, wrap: f32| {
        let mut job = egui::text::LayoutJob::single_section(t.as_str().to_string(), egui::TextFormat { font_id: f.clone(), color, line_height: line, ..Default::default() });
        job.wrap.max_width = wrap;
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    // A password is not text to recase (`TEXTUAL`).
    let cased = enabled && !password && case_keys(ui, id, text);
    let edit = match line {
        None => egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER).password(password),
        Some(_) => egui::TextEdit::multiline(text).layouter(&mut layouter),
    };
    let edit = edit.id(id).frame(egui::Frame::NONE).font(font).text_color(color).hint_text(hint).desired_width(inner.width()).interactive(enabled);
    let mut resp = ui.put(inner, edit);
    if cased {
        resp.mark_changed();
    }
    resp
}

/// `wireCaseKeys`: in the text field `id` while it has the keyboard,
/// Ctrl+Maj+U / Ctrl+Maj+L, or Alt+U / Alt+L (IBus takes Ctrl+Maj+U for
/// Unicode entry), put the selection in capitals or in small letters, and
/// keep it selected so that the two can be tried in turn. Called before
/// the field reads its events: the key is taken, and the letter some
/// systems type with Alt too. Answers whether the text changed.
pub fn case_keys(ui: &Ui, id: egui::Id, text: &mut String) -> bool {
    use egui::text::{CCursor, CCursorRange};
    if !ui.memory(|m| m.has_focus(id)) {
        return false;
    }
    let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) else { return false };
    let Some(range) = st.cursor.char_range() else { return false };
    let (i, j): (usize, usize) = (range.primary.index.into(), range.secondary.index.into());
    let (a, b) = (i.min(j), i.max(j));
    if a == b {
        return false;
    }
    let upper = ui.input_mut(|i| {
        let at = i.events.iter().position(|e| {
            matches!(e, egui::Event::Key { key: egui::Key::U | egui::Key::L, pressed: true, modifiers: m, .. }
                if (m.command && m.shift && !m.alt) || (m.alt && !m.command && !m.shift))
        })?;
        let egui::Event::Key { key, .. } = i.events.remove(at) else { return None };
        let letter = if key == egui::Key::U { "u" } else { "l" };
        i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t.eq_ignore_ascii_case(letter)));
        Some(key == egui::Key::U)
    });
    let Some(upper) = upper else { return false };
    let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(k, _)| k);
    let (from, to) = (byte(a), byte(b));
    let t = if upper { text[from..to].to_uppercase() } else { text[from..to].to_lowercase() };
    let n = t.chars().count();
    text.replace_range(from..to, &t);
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(a + n))));
    st.store(ui.ctx(), id);
    true
}

/// A checkbox as Chrome draws one with `accent-color`: 13 px, its corners
/// 2 px, ticked white on the accent.
pub fn check(painter: &egui::Painter, p: &Palette, r: Rect, on: bool) {
    if on {
        painter.rect_filled(r, 2.0, p.accent);
        let at = |dx: f32, dy: f32| r.min + vec2(dx, dy);
        painter.line(vec![at(2.5, 6.5), at(5.5, 9.5), at(10.5, 3.0)], Stroke::new(1.8, Color32::WHITE));
    } else {
        painter.rect(r, 2.0, p.bg_panel, Stroke::new(1.0, p.text_faint), egui::StrokeKind::Inside);
    }
}

/// `.badge`: a 19 px pill, a 6 px dot, the word in 12 px 500.
#[derive(Clone)]
pub struct Badge {
    pub text: String,
    pub ground: Color32,
    pub ink: Color32,
    pub dot: Color32,
}

impl Badge {
    pub fn width(&self, painter: &egui::Painter) -> f32 {
        7.0 + 6.0 + 5.0 + painter.layout_no_wrap(self.text.clone(), sans(12.0, 500), self.ink).size().x + 7.0
    }

    /// Draws it from `left_mid`, `scale` times its size; answers its box.
    pub fn paint(&self, painter: &egui::Painter, left_mid: Pos2, scale: f32) -> Rect {
        let g = painter.layout_no_wrap(self.text.clone(), sans(12.0 * scale, 500), self.ink);
        let r = Rect::from_min_size(pos2(left_mid.x, left_mid.y - 9.5 * scale), vec2((7.0 + 6.0 + 5.0 + 7.0) * scale + g.size().x, 19.0 * scale));
        painter.rect_filled(r, 4.0 * scale, self.ground);
        painter.circle_filled(pos2(r.left() + 10.0 * scale, r.center().y), 3.0 * scale, self.dot);
        painter.galley(pos2(r.left() + 18.0 * scale, r.center().y - g.size().y / 2.0), g, self.ink);
        r
    }
}

/// A panel's head as it draws it: its badge and its name, which travel from
/// one panel to the next when the seat changes shape (motion.rs).
#[derive(Clone)]
pub struct Head {
    pub badge: Option<(Pos2, Badge)>,
    /// The name's lines, the first one's left middle, the font, the colour,
    /// and how far apart the lines are.
    pub name: (Pos2, Vec<String>, f32, Color32, f32),
}

impl Head {
    /// The name's width: its widest line.
    pub fn name_width(&self, painter: &egui::Painter) -> f32 {
        let (_, lines, size, color, _) = &self.name;
        lines.iter().map(|l| painter.layout_no_wrap(l.clone(), sans(*size, 550), *color).size().x).fold(0.0, f32::max)
    }

    /// Draws the name from `left_mid`, `scale` times its size.
    pub fn paint_name(&self, painter: &egui::Painter, left_mid: Pos2, scale: f32) {
        let (_, lines, size, color, pitch) = &self.name;
        for (k, l) in lines.iter().enumerate() {
            painter.text(left_mid + vec2(0.0, k as f32 * pitch * scale), egui::Align2::LEFT_CENTER, l, sans(size * scale, 550), *color);
        }
    }

    pub fn paint(&self, painter: &egui::Painter) {
        if let Some((at, b)) = &self.badge {
            b.paint(painter, *at, 1.0);
        }
        self.paint_name(painter, self.name.0, 1.0);
    }
}

/// The page's icons, as index.html writes them, `currentColor` made white so
/// that a tint gives them their colour.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Brand,
    BrandLight,
    Compare,
    Timing,
    Changes,
    Scenarios,
    Search,
    Fit,
    Refresh,
    Sun,
    Moon,
    Settings,
    Minimize,
    Maximize,
    Restore,
    Close,
    Console,
    /// `#stale-btn`'s turning arrow.
    Stale,
    /// The settings' tabs (`.sheet-tab svg`), 15 px.
    TabInstances,
    TabRepo,
    TabSnowflake,
    TabAppearance,
    TabSql,
    TabStorage,
}

impl Icon {
    const ALL: [Icon; 24] = [
        Icon::Brand,
        Icon::BrandLight,
        Icon::Compare,
        Icon::Timing,
        Icon::Changes,
        Icon::Scenarios,
        Icon::Search,
        Icon::Fit,
        Icon::Refresh,
        Icon::Sun,
        Icon::Moon,
        Icon::Settings,
        Icon::Minimize,
        Icon::Maximize,
        Icon::Restore,
        Icon::Close,
        Icon::Console,
        Icon::Stale,
        Icon::TabInstances,
        Icon::TabRepo,
        Icon::TabSnowflake,
        Icon::TabAppearance,
        Icon::TabSql,
        Icon::TabStorage,
    ];

    /// The SVG and the size the page draws it at.
    fn svg(self) -> (&'static str, f32) {
        match self {
            // legato's mark, index.html's #legato-mark in the dark theme's
            // tones and then in the light one's (app.css's --mark-*), 22 px in
            // its 25 px button: drawn as it is, not tinted.
            Icon::Brand => (
                r##"<svg width="22" height="22" viewBox="1 1 22 22" xmlns="http://www.w3.org/2000/svg"><g fill="none" stroke="#8f83f6" stroke-width="1.4" stroke-linecap="round"><path d="M9 6.8C12 6.8 12 12 15 12"/><path d="M9 17.2C12 17.2 12 12 15 12"/></g><rect x="3" y="4.6" width="6" height="4.4" rx="1.5" fill="#c3bbff"/><rect x="3" y="15" width="6" height="4.4" rx="1.5" fill="#a397fa"/><rect x="15" y="9.8" width="6" height="4.4" rx="1.5" fill="#8677f2"/></svg>"##,
                22.0,
            ),
            Icon::BrandLight => (
                r##"<svg width="22" height="22" viewBox="1 1 22 22" xmlns="http://www.w3.org/2000/svg"><g fill="none" stroke="#9d92f2" stroke-width="1.4" stroke-linecap="round"><path d="M9 6.8C12 6.8 12 12 15 12"/><path d="M9 17.2C12 17.2 12 12 15 12"/></g><rect x="3" y="4.6" width="6" height="4.4" rx="1.5" fill="#8b7cf0"/><rect x="3" y="15" width="6" height="4.4" rx="1.5" fill="#6f5fe3"/><rect x="15" y="9.8" width="6" height="4.4" rx="1.5" fill="#5340c4"/></svg>"##,
                22.0,
            ),
            Icon::Compare => (
                r#"<svg width="14" height="14" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M2.5 5.5h10M10 3l2.5 2.5L10 8M13.5 10.5h-10M6 8l-2.5 2.5L6 13" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                14.0,
            ),
            Icon::Timing => (
                r#"<svg width="14" height="14" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><circle cx="8" cy="9" r="5.2" stroke="currentColor" stroke-width="1.3"/><path d="M8 6.3V9l1.8 1.2M6.3 1.8h3.4" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                14.0,
            ),
            Icon::Changes => (
                r#"<svg width="14" height="14" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M2.2 8a5.8 5.8 0 1 0 1.7-4.1M2 1.8v2.6h2.6M8 5v3.2l2.2 1.4" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                14.0,
            ),
            Icon::Scenarios => (
                r#"<svg width="14" height="14" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="1.3"/><path d="M6.6 5.6v4.8L10.4 8z" fill="currentColor"/></svg>"#,
                14.0,
            ),
            Icon::Search => (
                r#"<svg width="13" height="13" viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><circle cx="6" cy="6" r="4.2" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M9.2 9.2L12.5 12.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>"#,
                13.0,
            ),
            Icon::Fit => (
                r#"<svg width="13" height="13" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><circle cx="8" cy="8" r="4.75" stroke="currentColor" stroke-width="1.3"/><path d="M8 1v2.5M8 12.5V15M1 8h2.5M12.5 8H15" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="8" cy="8" r="1.4" fill="currentColor"/></svg>"#,
                13.0,
            ),
            Icon::Refresh => (
                r#"<svg width="12" height="12" viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><path d="M12 7a5 5 0 1 1-1.6-3.7M12 1.5V4.2H9.3" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                12.0,
            ),
            Icon::Sun => (
                r#"<svg width="13" height="13" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><circle cx="8" cy="8" r="3" stroke="currentColor" stroke-width="1.3"/><path d="M8 1v1.6M8 13.4V15M1 8h1.6M13.4 8H15M3.05 3.05l1.15 1.15M11.8 11.8l1.15 1.15M12.95 3.05L11.8 4.2M4.2 11.8l-1.15 1.15" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>"#,
                13.0,
            ),
            Icon::Moon => (
                r#"<svg width="13" height="13" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M13.5 10.2A5.9 5.9 0 0 1 5.8 2.5a6.1 6.1 0 1 0 7.7 7.7Z" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/></svg>"#,
                13.0,
            ),
            Icon::Settings => (
                r#"<svg width="13" height="13" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M2 4.5h5.6M13.4 4.5H14M2 11.5h0.6M8.4 11.5H14" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="10.5" cy="4.5" r="1.9" stroke="currentColor" stroke-width="1.3"/><circle cx="5.5" cy="11.5" r="1.9" stroke="currentColor" stroke-width="1.3"/></svg>"#,
                13.0,
            ),
            Icon::Minimize => (
                r#"<svg width="12" height="12" viewBox="0 0 12 12" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M2.5 6h7" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg>"#,
                12.0,
            ),
            Icon::Maximize => (
                r#"<svg width="12" height="12" viewBox="0 0 12 12" fill="none" xmlns="http://www.w3.org/2000/svg"><rect x="2.5" y="2.5" width="7" height="7" rx="1.2" stroke="currentColor" stroke-width="1.2"/></svg>"#,
                12.0,
            ),
            Icon::Restore => (
                r#"<svg width="12" height="12" viewBox="0 0 12 12" fill="none" xmlns="http://www.w3.org/2000/svg"><rect x="2.5" y="4" width="5.5" height="5.5" rx="1" stroke="currentColor" stroke-width="1.2"/><path d="M4.5 2.5h4a1 1 0 0 1 1 1v4" stroke="currentColor" stroke-width="1.2"/></svg>"#,
                12.0,
            ),
            Icon::Close => (
                r#"<svg width="12" height="12" viewBox="0 0 12 12" fill="none" xmlns="http://www.w3.org/2000/svg"><path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/></svg>"#,
                12.0,
            ),
            Icon::Console => (
                r#"<svg width="13" height="13" viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><path d="M2.5 4.5l3 2.5-3 2.5M7 10h4.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                13.0,
            ),
            Icon::Stale => (
                r#"<svg width="13" height="13" viewBox="0 0 14 14" xmlns="http://www.w3.org/2000/svg"><path d="M11.5 7a4.5 4.5 0 1 1-1.4-3.25M11.5 2v2.5H9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
                13.0,
            ),
            Icon::TabInstances => (
                r#"<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><rect x="2" y="2.5" width="12" height="4.5" rx="1.2"/><rect x="2" y="9" width="12" height="4.5" rx="1.2"/><path d="M4.5 4.75h.01M4.5 11.25h.01"/></svg>"#,
                15.0,
            ),
            Icon::TabRepo => (
                r#"<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><circle cx="4" cy="3.5" r="1.4"/><circle cx="4" cy="12.5" r="1.4"/><circle cx="12" cy="6.5" r="1.4"/><path d="M4 5v6M12 8v.5C12 10 10.5 10 9 10H7a3 3 0 0 0-3 2"/></svg>"#,
                15.0,
            ),
            Icon::TabSnowflake => (
                r#"<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M8 1.5v13M2.4 4.75l11.2 6.5M2.4 11.25l11.2-6.5"/></svg>"#,
                15.0,
            ),
            Icon::TabAppearance => (
                r#"<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><circle cx="8" cy="8" r="5.5"/><path d="M8 2.5v11a5.5 5.5 0 0 0 0-11z" fill="currentColor"/></svg>"#,
                15.0,
            ),
            Icon::TabSql => (
                r#"<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><path d="M5.5 4.5L2 8l3.5 3.5M10.5 4.5L14 8l-3.5 3.5"/></svg>"#,
                15.0,
            ),
            Icon::TabStorage => (
                r#"<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" xmlns="http://www.w3.org/2000/svg"><ellipse cx="8" cy="4" rx="5.5" ry="2"/><path d="M2.5 4v8c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2V4M2.5 8c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2"/></svg>"#,
                15.0,
            ),
        }
    }

    fn uri(self) -> String {
        format!("bytes://icon{}.svg", Icon::ALL.iter().position(|&i| i == self).unwrap())
    }

    /// The page's size for the icon.
    pub fn size(self) -> f32 {
        self.svg().1
    }

    /// Paints the icon centred on `at`, in `color`.
    pub fn paint(self, ui: &Ui, at: Pos2, color: Color32) {
        let s = self.size();
        let rect = Rect::from_center_size(at, Vec2::splat(s));
        egui::Image::new(self.uri()).tint(color).fit_to_exact_size(Vec2::splat(s)).paint_at(ui, rect);
    }
}

/// Makes the icons known to egui's loaders, once.
pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
    read_still();
    // A box that learns its size while drawing (a panel switching what it
    // shows) may need a pass to place itself and one to measure: neither
    // is shown.
    ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::new(3).unwrap());
    for i in Icon::ALL {
        let svg = i.svg().0.replace("currentColor", "#ffffff");
        ctx.include_bytes(i.uri(), svg.into_bytes());
    }
}

/// The glass of the floating surfaces, the native client's own (the page
/// keeps them opaque, WebKitGTK blurring every backdrop again on every
/// frame): what is under them blurred by this many points, saturated by
/// this much, through their ground at `GLASS_GROUND`.
pub const GLASS_BLUR: f32 = 14.0;
pub const GLASS_SATURATE: f32 = 1.8;
pub const GLASS_GROUND: f32 = 0.45;

/// A floating surface: `--shadow-md` (a soft drop and a close one), its
/// glass, its ground, its border, and on a dark theme the inset light on
/// its top edge.
pub fn surface(painter: &egui::Painter, rect: Rect, radius: f32, p: &Palette) {
    // Taken before the shadow: a box-shadow is not drawn under its box.
    let glass = super::blur::backdrop(painter.ctx(), painter.layer_id(), rect, radius, GLASS_BLUR, GLASS_SATURATE);
    let (near, far) = if p.dark { (0.28, 0.30) } else { (0.04, 0.05) };
    let tint = if p.dark { Color32::BLACK } else { Color32::from_rgb(16, 18, 22) };
    let cr = CornerRadius::same(radius as u8);
    for (y, blur, a) in [(6, 18, far), (1, 2, near)] {
        painter.add(Shadow { offset: [0, y], blur, spread: 0, color: tint.gamma_multiply(a) }.as_shape(rect, cr));
    }
    let ground = match glass {
        Some(g) => {
            painter.add(g);
            p.bg_panel.gamma_multiply(GLASS_GROUND)
        }
        None => p.bg_panel,
    };
    painter.rect_filled(rect, radius, ground);
    painter.rect_stroke(rect, radius, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    if p.dark {
        let top = Rect::from_min_max(rect.min + vec2(radius, 1.0), pos2(rect.right() - radius, rect.top() + 2.0));
        painter.rect_filled(top, 0.0, Color32::from_white_alpha(13));
    }
}

/// What an island holds, measured before it is drawn so that a group can be
/// set against the right edge of the window.
#[derive(Clone)]
pub enum Item<'a> {
    /// `.brand`, the way home, and the app's name beside it, the root of
    /// the path the bar reads as (`.brand-name`, then « / »).
    Brand(Option<&'a str>),
    /// `.select`, with its value, as wide as its widest option — which is
    /// how a `<select>` is sized.
    Select(&'a str, f32),
    /// `.topbar-project`: "/" then the project, at most 220 px.
    Project(&'a str),
    /// `.btn.btn-quiet`, glyph and word, either optional.
    Button(Option<Icon>, Option<&'a str>),
    /// `.island-window .btn`: 30 px wide, the close one red under the pointer.
    Window(Icon),
    /// `.island-sep`.
    Sep,
    /// `.stats`: counts in bold, then their word, dot between.
    Stats(&'a [(String, &'static str)]),
}

impl Item<'_> {
    pub fn width(&self, ui: &Ui) -> f32 {
        let w = |t: &str, font: egui::FontId| ui.painter().layout_no_wrap(t.to_string(), font, Color32::WHITE).size().x;
        match self {
            Item::Brand(None) => 29.0,
            Item::Brand(Some(t)) => 29.0 + 2.0 + w(t, sans(15.0, 650)) - 15.0 * 0.02 * t.chars().count() as f32 + 8.0 + w("/", sans(13.0, 400)),
            Item::Select(_, widest) => 1.0 + 9.0 + widest + 22.0 + 1.0,
            Item::Project(t) => 4.0 + w("/", sans(13.0, 400)) + 8.0 + w(t, sans(13.0, 550)).min(220.0 - 4.0 - 9.0 - 16.0) + 9.0,
            // A 1 px border, transparent, on each side of every `.btn`.
            Item::Button(i, None) => 1.0 + 9.0 + i.map_or(0.0, |i| i.size()) + 9.0 + 1.0,
            Item::Button(i, Some(t)) => 1.0 + 9.0 + i.map_or(0.0, |i| i.size() + 6.0 - 1.0) + w(t, sans(13.0, 450)) + 9.0 + 1.0,
            Item::Window(_) => 30.0,
            Item::Sep => 7.0,
            Item::Stats(parts) => {
                let mut x = 12.0;
                for (i, (n, word)) in parts.iter().enumerate() {
                    if i > 0 {
                        x += 10.0 + w("·", sans(12.0, 400)) + 10.0;
                    }
                    if !n.is_empty() {
                        x += w(n, sans(12.0, 500));
                    }
                    if !n.is_empty() && !word.is_empty() {
                        x += 10.0;
                    }
                    if !word.is_empty() {
                        x += w(word, sans(12.0, 400));
                    }
                }
                x + 12.0 - 4.0
            }
        }
    }
}

/// The width an island of `items` takes: 3 px of padding and a border on
/// each side, 2 px between items (none in the window's).
pub fn island_width(ui: &Ui, items: &[Item]) -> f32 {
    let gap = if items.iter().all(|i| matches!(i, Item::Window(_))) { 0.0 } else { 2.0 };
    8.0 + items.iter().map(|i| i.width(ui)).sum::<f32>() + gap * (items.len().max(1) - 1) as f32
}

/// Draws an island of `items` with its left edge at `left`, and answers the
/// item clicked, by index.
pub fn island(ui: &mut Ui, p: &Palette, left: Pos2, items: &[Item]) -> (Rect, Option<usize>) {
    island_busy(ui, p, left, items, None)
}

/// `island`, item `busy` at 0.55 while its read is out (`.btn[aria-busy]`).
pub fn island_busy(ui: &mut Ui, p: &Palette, left: Pos2, items: &[Item], busy: Option<usize>) -> (Rect, Option<usize>) {
    let rect = Rect::from_min_size(left, vec2(island_width(ui, items), ISLAND_H));
    surface(ui.painter(), rect, RADIUS_LG, p);
    let _ = ui.interact(rect, ui.scope_id().with(("island", left.x as i32)), Sense::hover());
    let gap = if items.iter().all(|i| matches!(i, Item::Window(_))) { 0.0 } else { 2.0 };
    let mut x = rect.left() + 4.0;
    let mut clicked = None;
    for (n, item) in items.iter().enumerate() {
        let w = item.width(ui);
        let r = Rect::from_min_size(pos2(x, rect.center().y - 27.0 / 2.0), vec2(w, 27.0));
        let opacity = ui.opacity();
        if busy == Some(n) {
            ui.multiply_opacity(0.55);
        }
        if draw(ui, p, item, r, n).clicked() {
            clicked = Some(n);
        }
        ui.set_opacity(opacity);
        x += w + gap;
    }
    (rect, clicked)
}

fn draw(ui: &mut Ui, p: &Palette, item: &Item, r: Rect, n: usize) -> Response {
    let id = ui.scope_id().with(("item", r.left() as i32, n));
    match item {
        Item::Brand(name) => {
            let square = Rect::from_min_size(pos2(r.left(), r.center().y - 12.5), vec2(25.0, 25.0));
            let resp = ui.interact(square, id, Sense::click());
            ui.painter().rect_filled(square, 7.0, p.bg_hover.gamma_multiply(hover(ui, &resp)));
            let mark = if p.dark { Icon::Brand } else { Icon::BrandLight };
            mark.paint(ui, square.center(), Color32::WHITE);
            if let Some(t) = name {
                let x = square.right() + 4.0 + 2.0;
                let mut job = egui::text::LayoutJob::default();
                job.append(t, 0.0, egui::TextFormat { font_id: sans(15.0, 650), color: p.text, extra_letter_spacing: -15.0 * 0.02, ..Default::default() });
                let g = ui.painter().layout_job(job);
                let slash_x = x + g.size().x + 8.0;
                ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, p.text);
                ui.painter().text(pos2(slash_x, r.center().y), egui::Align2::LEFT_CENTER, "/", sans(13.0, 400), p.text_faint);
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        }
        Item::Select(t, _) => {
            // In an island the select loses its box: `.island .select`.
            let resp = ui.interact(r, id, Sense::click());
            ui.painter().rect_filled(r, RADIUS_SM, p.bg_hover.gamma_multiply(hover(ui, &resp)));
            ui.painter().text(pos2(r.left() + 10.0, r.center().y), egui::Align2::LEFT_CENTER, *t, sans(13.0, 400), p.text);
            // The caret: the right and bottom sides of a 7 px square turned
            // 45°, 8 px from the right edge.
            let c = pos2(r.right() - 1.0 - 8.0 - 3.5, r.center().y - 0.5);
            let d = 3.5 * std::f32::consts::SQRT_2;
            ui.painter().line(vec![c + vec2(-d, 0.0), c + vec2(0.0, d), c + vec2(d, 0.0)], Stroke::new(1.3, p.text_faint));
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        }
        Item::Project(t) => {
            let slash = ui.painter().layout_no_wrap("/".into(), sans(13.0, 400), p.text_faint);
            let x = r.left() + 4.0;
            let room = r.right() - 9.0 - (x + slash.size().x + 8.0);
            let font = sans(13.0, 550);
            let name = super::canvas::truncate(t, room, |s| ui.painter().layout_no_wrap(s.into(), font.clone(), p.text).size().x);
            let sw = slash.size().x;
            ui.painter().galley(pos2(x, r.center().y - slash.size().y / 2.0), slash, p.text_faint);
            ui.painter().text(pos2(x + sw + 8.0, r.center().y), egui::Align2::LEFT_CENTER, name, font, p.text);
            ui.interact(r, id, Sense::hover())
        }
        Item::Button(icon, text) => quiet_button(ui, p, r, id, *icon, *text),
        Item::Window(icon) => {
            let resp = ui.interact(r, id, Sense::click());
            let close = *icon == Icon::Close;
            let h = hover(ui, &resp);
            ui.painter().rect_filled(r, RADIUS_SM, if close { p.danger } else { p.bg_hover }.gamma_multiply(h));
            icon.paint(ui, r.center(), mix(p.text_dim, if close { Color32::WHITE } else { p.text }, h));
            resp
        }
        Item::Sep => {
            ui.painter().vline(r.center().x, (r.center().y - 8.0)..=(r.center().y + 8.0), Stroke::new(1.0, p.border));
            ui.interact(r, id, Sense::hover())
        }
        Item::Stats(parts) => {
            let mut x = r.left() + 12.0 - 4.0;
            let y = r.center().y;
            let text = |x: f32, t: &str, font: egui::FontId, c: Color32| {
                let g = ui.painter().layout_no_wrap(t.to_string(), font, c);
                let w = g.size().x;
                ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, c);
                w
            };
            for (i, (n, word)) in parts.iter().enumerate() {
                if i > 0 {
                    x += 10.0;
                    x += text(x, "·", sans(12.0, 400), p.text_faint.gamma_multiply(0.35));
                    x += 10.0;
                }
                if !n.is_empty() {
                    x += text(x, n, sans(12.0, 500), p.text_dim);
                }
                if !n.is_empty() && !word.is_empty() {
                    x += 10.0;
                }
                if !word.is_empty() {
                    let c = if *word == "cache" { p.ok } else { p.text_faint };
                    x += text(x, word, sans(12.0, 400), c);
                }
            }
            ui.interact(r, id, Sense::hover())
        }
    }
}

/// `.btn.btn-quiet`: 27 px high, 9 px of padding, an optional glyph a shade
/// quieter than its word.
fn quiet_button(ui: &mut Ui, p: &Palette, rect: Rect, id: egui::Id, icon: Option<Icon>, text: Option<&str>) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    // `:hover` then `:active`, each coming in over --dur.
    let h = hover(ui, &resp);
    let down = fade(ui, id.with("active"), resp.is_pointer_button_down_on());
    ui.painter().rect_filled(rect, RADIUS_SM, mix(p.bg_hover, p.bg_active, down).gamma_multiply(h.max(down)));
    let color = mix(p.text_dim, p.text, h);
    match (icon, text) {
        (Some(i), None) => i.paint(ui, rect.center(), color),
        (icon, Some(t)) => {
            let mut x = rect.left() + 10.0;
            if let Some(i) = icon {
                x -= 1.0;
                i.paint(ui, pos2(x + i.size() / 2.0, rect.center().y), color.gamma_multiply(0.8));
                x += i.size() + 6.0;
            }
            ui.painter().text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, t, sans(13.0, 450), color);
        }
        (None, None) => {}
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `--scrim`: what dims the page under the palette and the sheets.
pub fn scrim(p: &Palette) -> Color32 {
    if p.dark { Color32::from_black_alpha(158) } else { Color32::from_rgba_unmultiplied(16, 18, 22, 82) }
}

pub fn accent_hover(p: &Palette) -> Color32 {
    if p.dark { Color32::from_rgb(0x84, 0x76, 0xee) } else { Color32::from_rgb(0x4e, 0x3c, 0xb4) }
}

/// A box of the canvas dock: 30 px high, `--radius`, glass like the islands.
pub fn dock_box(painter: &egui::Painter, rect: Rect, p: &Palette) {
    surface(painter, rect, RADIUS, p);
}

/// `.lens-seg.lens-lit` in the dock box `r`: its words in the accent, then
/// a cross; the hover in the accent's wash. Answers a click.
pub fn lens_lit(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &str) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let h = hover(ui, &resp);
    painter.rect_filled(r.shrink(1.0), RADIUS - 1.0, p.accent_soft.gamma_multiply(h));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let c = mix(p.accent, accent_hover(p), h);
    painter.text(pos2(r.left() + 11.0, r.center().y), egui::Align2::LEFT_CENTER, text, sans(12.0, 500), c);
    let k = pos2(r.right() - 11.0 - 4.5, r.center().y);
    let st = Stroke::new(1.6, c.gamma_multiply(0.7));
    painter.line_segment([k + vec2(-2.25, -2.25), k + vec2(2.25, 2.25)], st);
    painter.line_segment([k + vec2(2.25, -2.25), k + vec2(-2.25, 2.25)], st);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn french_punctuation_keeps_to_its_word() {
        assert_eq!(unbreakable("pas : les « mots » ?"), "pas\u{a0}: les «\u{a0}mots\u{a0}»\u{a0}?");
    }

    #[test]
    fn the_curves_are_app_css_ones() {
        // cubic-bezier(0.4, 0, 0.2, 1) at its middle, as a browser gives it.
        assert!((ease(0.5) - 0.7756).abs() < 0.002, "{}", ease(0.5));
        assert_eq!((ease(0.0), ease(1.0)), (0.0, 1.0));
        // --ease-morph's points, and between two of them.
        assert_eq!(ease_morph(1.0 / 32.0), 0.023);
        assert!((ease_morph(0.06 / 0.42) - 0.285).abs() < 0.005);
        assert_eq!(ease_morph(2.0), 1.0);
    }
}

/// `.seg.seg-compact` with its top-left at `at`: 28 px, its buttons 22 px
/// with 9 px either side of their word, the pressed one in the accent, the
/// others' hover coming in over --dur. Answers its box and the button clicked.
pub fn seg(ui: &mut Ui, painter: &egui::Painter, p: &Palette, at: Pos2, id: egui::Id, labels: &[&str], pressed: Option<usize>) -> (Rect, Option<usize>) {
    let labels: Vec<(&str, Option<usize>)> = labels.iter().map(|l| (*l, None)).collect();
    seg_with(ui, painter, p, at, id, &labels, pressed)
}

/// `seg` whose buttons end on a count, `.ds-count`: faint, at 450.
pub fn seg_counted(ui: &mut Ui, painter: &egui::Painter, p: &Palette, at: Pos2, id: egui::Id, labels: &[(&str, usize)], pressed: Option<usize>) -> (Rect, Option<usize>) {
    let labels: Vec<(&str, Option<usize>)> = labels.iter().map(|(l, n)| (*l, Some(*n))).collect();
    seg_with(ui, painter, p, at, id, &labels, pressed)
}

/// A button's word, and its count after a space, in `ink`.
fn seg_label(painter: &egui::Painter, p: &Palette, (word, count): (&str, Option<usize>), ink: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(word.into(), sans(12.0, 500), ink);
    if let Some(n) = count {
        job.append(&format!(" {n}"), 0.0, egui::TextFormat::simple(sans(12.0, 450), p.text_faint));
    }
    painter.layout_job(job)
}

fn seg_with(ui: &mut Ui, painter: &egui::Painter, p: &Palette, at: Pos2, id: egui::Id, labels: &[(&str, Option<usize>)], pressed: Option<usize>) -> (Rect, Option<usize>) {
    let widths: Vec<f32> = labels.iter().map(|l| 9.0 + seg_label(painter, p, *l, p.text).size().x + 9.0).collect();
    let seg = Rect::from_min_size(at, vec2(3.0 + widths.iter().sum::<f32>() + 2.0 * (labels.len() as f32 - 1.0) + 3.0, 28.0));
    painter.rect(seg, RADIUS, p.bg_elevated, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let mut clicked = None;
    let mut x = seg.left() + 3.0;
    for (k, (l, w)) in labels.iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, seg.center().y - 11.0), vec2(*w, 22.0));
        let bid = id.with(k);
        let resp = ui.interact(r, bid, Sense::click());
        let hover = fade(ui, bid, resp.hovered());
        let (fill, c) = if pressed == Some(k) { (p.accent_soft, p.accent) } else { (p.bg_hover.gamma_multiply(hover), mix(p.text_dim, p.text, hover)) };
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        painter.rect_filled(r, RADIUS - 3.0, fill);
        let g = seg_label(painter, p, *l, c);
        painter.galley(r.center() - g.size() / 2.0, g, c);
        if resp.clicked() {
            clicked = Some(k);
        }
        x += w + 2.0;
    }
    (seg, clicked)
}

/// What `seg` takes across for `labels`.
pub fn seg_width(painter: &egui::Painter, p: &Palette, labels: &[&str]) -> f32 {
    let words: f32 = labels.iter().map(|v| 9.0 + painter.layout_no_wrap(v.to_string(), sans(12.0, 500), p.text).size().x + 9.0).sum();
    3.0 + words + 2.0 * (labels.len() as f32 - 1.0) + 3.0
}

/// `.btn-tiny`'s width for `text`.
pub fn tiny_width(painter: &egui::Painter, p: &Palette, text: &str) -> f32 {
    painter.layout_no_wrap(text.into(), sans(12.0, 450), p.text).size().x + 16.0
}

/// `.btn.btn-tiny` in `r`: quiet, its hover coming in over --dur; `.armed`
/// puts its border and word in the warning's colour. Answers a click.
pub fn tiny(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &str, armed: bool) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let hover = fade(ui, id, resp.hovered());
    let warn = fade(ui, id.with("armed"), armed);
    painter.rect_filled(r, RADIUS_SM, p.bg_hover.gamma_multiply(hover));
    if warn > 0.0 {
        painter.rect_stroke(r, RADIUS_SM, Stroke::new(1.0, p.warn.gamma_multiply(warn)), egui::StrokeKind::Inside);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    painter.text(r.center(), egui::Align2::CENTER_CENTER, text, sans(12.0, 450), mix(mix(p.text_dim, p.text, hover), p.warn, warn));
    resp.clicked()
}

/// `.btn.btn-tiny.btn-primary` in `r`. Answers a click.
pub fn tiny_primary(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &str) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let hover = fade(ui, id, resp.hovered());
    painter.rect_filled(r, RADIUS_SM, mix(p.accent, accent_hover(p), hover));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    painter.text(r.center(), egui::Align2::CENTER_CENTER, text, sans(12.0, 500), Color32::WHITE);
    resp.clicked()
}

/// `select.input` in `r`, showing `text`: the field's box with the
/// engine's chevron, its words `pad` and Chrome's 4 px in, the chevron
/// 9.5 px from the end whatever the padding — the list it opens is the
/// owner's, a `menu` under it.
pub fn select(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &str, pad: f32) -> Response {
    select_sized(ui, painter, p, r, id, text, pad, 12.0)
}

/// `select` in words of `size`: a `.input` outside a `.ds-body` keeps
/// its 13 px.
#[allow(clippy::too_many_arguments)]
pub fn select_sized(ui: &mut Ui, painter: &egui::Painter, p: &Palette, r: Rect, id: egui::Id, text: &str, pad: f32, size: f32) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    let hovered = fade(ui, id.with("hover"), resp.hovered());
    painter.rect(r, RADIUS_SM, p.bg_panel, Stroke::new(1.0, mix(p.border, p.border_strong, hovered)), egui::StrokeKind::Inside);
    let font = sans(size, 400);
    let text = super::canvas::truncate(text, r.width() - 2.0 * pad - 22.0, |t| painter.layout_no_wrap(t.into(), font.clone(), p.text).size().x);
    painter.text(pos2(r.left() + 1.0 + pad + 4.0, r.center().y), egui::Align2::LEFT_CENTER, text, font, p.text);
    let (x, y) = (r.right() - 9.5, r.center().y);
    painter.line(vec![pos2(x - 4.5, y - 2.5), pos2(x, y + 2.0), pos2(x + 4.5, y - 2.5)], Stroke::new(1.75, p.text));
    resp
}

/// What `select` takes for its words: Chrome sizes it on its widest
/// option, the inherited spacing included, with the padding either side
/// and 22 px of border, inset and chevron.
pub fn select_width(painter: &egui::Painter, p: &Palette, options: &[&str], pad: f32) -> f32 {
    let width = |t: &str| painter.layout_no_wrap(t.to_string(), sans(12.0, 400), p.text).size().x + TRACK * t.chars().count() as f32;
    options.iter().map(|t| width(t)).fold(0.0, f32::max) + 2.0 * pad + 22.0
}

/// `.ed-note` from `top`: 12 px, 1.5 apart, 12 then 14 px in, wrapping in
/// `w`. Answers where it ends.
pub fn note(painter: &egui::Painter, p: &Palette, left: f32, top: f32, w: f32, text: &str, warn: bool) -> f32 {
    let color = if warn { p.warn } else { p.text_faint };
    // `white-space: normal`: a database's line breaks are spaces here.
    let text = unbreakable(&text.split_whitespace().collect::<Vec<_>>().join(" "));
    let mut job = egui::text::LayoutJob::single_section(text, egui::TextFormat { font_id: sans(12.0, 400), color, line_height: Some(18.0), extra_letter_spacing: TRACK, ..Default::default() });
    job.wrap.max_width = w - 28.0;
    let g = painter.layout_job(job);
    let h = g.size().y;
    painter.galley(pos2(left + 14.0, top + 12.0), g, color);
    top + 12.0 + h + 12.0
}

/// French punctuation held to its word, as a browser's line breaking does:
/// no line starts with « : », « ; », « ! », « ? » or a closing guillemet,
/// nor ends on an opening one.
pub fn unbreakable(text: &str) -> String {
    [(" :", "\u{a0}:"), (" ;", "\u{a0};"), (" !", "\u{a0}!"), (" ?", "\u{a0}?"), (" »", "\u{a0}»"), ("« ", "«\u{a0}")]
        .iter()
        .fold(text.to_string(), |t, (from, to)| t.replace(from, to))
}

/// skeleton.js's shapes.
#[derive(Clone, Copy)]
pub enum Skeleton {
    /// A list of saves: a dot, a line and a shorter one under it.
    List,
    /// Lines of code, indented in threes.
    Code,
    /// A table: a row of headings, then seven of cells, five across.
    Table,
}

impl Skeleton {
    /// `.skel`'s height.
    pub fn height(self) -> f32 {
        match self {
            Skeleton::List => 2.0 + 4.0 * 22.0 + 3.0 * 9.0 + 14.0,
            Skeleton::Code => 2.0 + 9.0 * 9.0 + 8.0 * 8.0 + 14.0,
            Skeleton::Table => 2.0 + 7.0 + 7.0 * 9.0 + 7.0 * 12.0 + 14.0,
        }
    }

    /// The bars from `top`, `w` wide, put up at `since`: they come in after
    /// 180 ms over --dur (`skel-in`) and shimmer every 1.5 s (`skel-sweep`).
    pub fn paint(self, ui: &Ui, painter: &egui::Painter, p: &Palette, left: f32, top: f32, w: f32, since: f64) {
        const WIDTHS: [f32; 8] = [62.0, 38.0, 78.0, 50.0, 70.0, 44.0, 84.0, 56.0];
        let width = |i: usize| WIDTHS[i % WIDTHS.len()] / 100.0;
        let now = ui.input(|i| i.time);
        let shown = progress(ui, now, since, 0.18, DUR, ease);
        if !still() {
            ui.ctx().request_repaint();
        }
        let sweep = (((now - since) / 1.5).fract()) as f32;
        let hi = mix(p.bg_hover, p.text, 0.09);
        let bar = |r: Rect| shimmer(painter, r, p.bg_hover.gamma_multiply(shown), hi.gamma_multiply(shown), sweep);
        let (x, inner) = (left + 14.0, w - 28.0);
        let mut y = top + 2.0;
        match self {
            Skeleton::List => {
                for r in 0..4 {
                    bar(Rect::from_min_size(pos2(x, y), vec2(18.0, 18.0)));
                    let (bx, bw) = (x + 28.0, inner - 28.0);
                    bar(Rect::from_min_size(pos2(bx, y), vec2(bw * width(r), 9.0)));
                    bar(Rect::from_min_size(pos2(bx, y + 15.0), vec2(bw * width(r + 3) / 2.0, 7.0)));
                    y += 22.0 + 9.0;
                }
            }
            Skeleton::Code => {
                for r in 0..9 {
                    bar(Rect::from_min_size(pos2(x + (r % 3) as f32 * 14.0, y), vec2(inner * width(r * 3), 9.0)));
                    y += 9.0 + 8.0;
                }
            }
            Skeleton::Table => {
                let cell = (inner - 4.0 * 14.0) / 5.0;
                for r in 0..8 {
                    let h = if r == 0 { 7.0 } else { 9.0 };
                    for c in 0..5 {
                        let share = if r == 0 { 0.55 } else { width(r * 2 + c * 3) };
                        let at = Rect::from_min_size(pos2(x + c as f32 * (cell + 14.0), y), vec2(cell * share, h));
                        if r == 0 {
                            // `.skel-row.head`: thinner, at 70 %.
                            shimmer(painter, at, p.bg_hover.gamma_multiply(shown * 0.7), hi.gamma_multiply(shown * 0.7), sweep);
                        } else {
                            bar(at);
                        }
                    }
                    y += h + 12.0;
                }
            }
        }
    }
}

/// A `.skel-bar`: a pill in `base` with its gradient's light band, 1.2 bars
/// wide, `t` of the way across from -0.5 to 1.5 bars, drawn column by column.
fn shimmer(painter: &egui::Painter, r: Rect, base: Color32, hi: Color32, t: f32) {
    let radius = (r.height() / 2.0).min(if r.width() == r.height() { r.width() / 2.0 } else { 5.0 });
    painter.rect_filled(r, radius, base);
    // No highlight under reduced motion: the bars stand still.
    if still() {
        return;
    }
    let w = r.width();
    let centre = r.left() - 0.5 * w + 2.0 * w * t;
    let (from, to) = ((centre - 0.6 * w).max(r.left()), (centre + 0.6 * w).min(r.right()));
    if from >= to {
        return;
    }
    let lit = |x: f32| mix(base, hi, (1.0 - (x - centre).abs() / (0.6 * w)).clamp(0.0, 1.0));
    // Inside the rounded ends: how far in from the top a column starts.
    let inset = |x: f32| {
        let d = (x - r.left()).min(r.right() - x);
        if d >= radius { 0.0 } else { radius - (radius * radius - (radius - d).powi(2)).max(0.0).sqrt() }
    };
    let mut mesh = egui::Mesh::default();
    let mut x = from;
    while x < to {
        let nx = (x + 1.0).min(to);
        let at = mesh.vertices.len() as u32;
        for (vx, vy) in [(x, r.top() + inset(x)), (nx, r.top() + inset(nx)), (nx, r.bottom() - inset(nx)), (x, r.bottom() - inset(x))] {
            mesh.colored_vertex(pos2(vx, vy), lit(vx));
        }
        mesh.add_triangle(at, at + 1, at + 2);
        mesh.add_triangle(at, at + 2, at + 3);
        x = nx;
    }
    painter.add(mesh);
}

/// `--shadow-md` under `r`.
pub fn lift_md(painter: &egui::Painter, p: &Palette, r: Rect, radius: f32) {
    let lift: &[(i8, u8, f32)] = if p.dark { &[(1, 2, 0.28), (6, 18, 0.3)] } else { &[(1, 2, 0.04), (4, 14, 0.05)] };
    let shade = if p.dark { Color32::BLACK } else { Color32::from_rgb(16, 18, 22) };
    for &(dy, blur, a) in lift {
        painter.add(egui::epaint::Shadow { offset: [0, dy], blur, spread: 0, color: shade.gamma_multiply(a) }.as_shape(r, radius));
    }
}

/// `--shadow-lg` under `r`, at `--radius-lg`.
pub fn lift_lg(painter: &egui::Painter, p: &Palette, r: Rect) {
    let lift: &[(i8, u8, f32)] = if p.dark { &[(1, 3, 0.30), (12, 32, 0.38)] } else { &[(1, 3, 0.05), (12, 32, 0.08)] };
    let shade = if p.dark { Color32::BLACK } else { Color32::from_rgb(16, 18, 22) };
    for &(dy, blur, a) in lift {
        painter.add(egui::epaint::Shadow { offset: [0, dy], blur, spread: 0, color: shade.gamma_multiply(a) }.as_shape(r, egui::CornerRadius::same(10)));
    }
}

/// One line of `openMenu`'s list.
pub enum Entry {
    Head(String),
    Sep,
    Item { label: String, hint: String, disabled: bool },
    /// `.menu-item-danger`: quiet until hovered, then the danger's.
    Danger { label: String, hint: String },
}

impl Entry {
    pub fn item(label: impl Into<String>) -> Entry {
        Entry::Item { label: label.into(), hint: String::new(), disabled: false }
    }
}

/// `.menu` at `at`, pulled back inside the window: as wide as its longest
/// entry, 194 to 340. Answers the item chosen, by its index in `entries`,
/// or `Some(None)` once a press elsewhere or the wheel closed it; Escape is
/// the owner's, which hears it first.
pub fn menu(ui: &Ui, p: &Palette, id: egui::Id, at: Pos2, entries: &[Entry]) -> Option<Option<usize>> {
    menu_at_least(ui, p, id, at, 0.0, entries)
}

/// `openMenu` from a button: the menu takes its island's place and is at
/// least as wide (the owner stops drawing the island meanwhile).
pub fn menu_from(ui: &Ui, p: &Palette, id: egui::Id, island: Rect, entries: &[Entry]) -> Option<Option<usize>> {
    menu_at_least(ui, p, id, island.min, island.width(), entries)
}

fn menu_at_least(ui: &Ui, p: &Palette, id: egui::Id, at: Pos2, min_w: f32, entries: &[Entry]) -> Option<Option<usize>> {
    let ctx = ui.ctx();
    let measure = |t: &str, f: egui::FontId| ctx.fonts_mut(|fo| fo.layout_no_wrap(t.into(), f, p.text).size().x);
    let hint_w = |h: &str| if h.is_empty() { 0.0 } else { 14.0 + (measure(h, sans(11.0, 400)) + 10.0).max(16.0) };
    let inner = entries
        .iter()
        .map(|e| match e {
            Entry::Head(t) => 16.0 + measure(t, sans(12.0, 500)),
            Entry::Sep => 0.0,
            Entry::Item { label, hint, .. } | Entry::Danger { label, hint } => 16.0 + measure(label, sans(13.0, 400)) + hint_w(hint),
        })
        .fold(0.0, f32::max);
    let screen = ctx.content_rect();
    let w = (inner + 12.0).clamp(194.0, 340.0f32.min(screen.width() - 16.0)).max(min_w);
    let height = |e: &Entry| match e {
        Entry::Head(_) => 5.0 + 12.0 * 1.45 + 7.0,
        Entry::Sep => 11.0,
        Entry::Item { .. } | Entry::Danger { .. } => 27.0,
    };
    let h = 12.0 + entries.iter().map(height).sum::<f32>();
    let x = at.x.min(screen.right() - w - 8.0).max(8.0);
    let y = at.y.min(screen.bottom() - h - 8.0).max(8.0);
    let mut picked = None;
    // The row the keys are on, for a list walked from its field (`suggest`).
    let hot = ui.data(|d| d.get_temp::<usize>(id.with("hot")));
    let shown = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pos2(x, y)).show(ctx, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::click());
        let painter = ui.painter();
        lift_md(painter, p, r, RADIUS_LG);
        painter.rect(r, RADIUS_LG, p.bg_panel, Stroke::new(1.0, p.border_strong), egui::StrokeKind::Inside);
        let mut top = r.top() + 6.0;
        for (i, e) in entries.iter().enumerate() {
            let row = Rect::from_min_size(pos2(r.left() + 6.0, top), vec2(w - 12.0, height(e)));
            top += row.height();
            match e {
                Entry::Head(t) => {
                    let font = sans(12.0, 500);
                    let t = super::canvas::truncate(t, row.width() - 16.0, |s| measure(s, font.clone()));
                    painter.text(pos2(row.left() + 8.0, row.top() + 5.0 + 12.0 * 1.45 / 2.0), egui::Align2::LEFT_CENTER, t, font, p.text_dim);
                }
                Entry::Sep => {
                    painter.hline((row.left() + 4.0)..=(row.right() - 4.0), row.center().y, Stroke::new(1.0, p.border));
                }
                Entry::Item { label, hint, .. } | Entry::Danger { label, hint } => {
                    let (disabled, danger) = match e {
                        Entry::Item { disabled, .. } => (*disabled, false),
                        _ => (false, true),
                    };
                    let resp = ui.interact(row, id.with(i), Sense::click());
                    let lit = (resp.hovered() || hot == Some(i)) && !disabled;
                    if lit {
                        painter.rect_filled(row, RADIUS_SM, if danger { p.danger.gamma_multiply(0.12) } else { p.bg_hover });
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let ink = match (disabled, danger) {
                        (true, _) => p.text_faint,
                        (_, true) if lit => p.danger,
                        (_, true) => p.text_dim,
                        _ => p.text,
                    };
                    let font = sans(13.0, 400);
                    let room = row.width() - 16.0 - hint_w(hint);
                    let label = super::canvas::truncate(label, room, |s| measure(s, font.clone()));
                    painter.text(pos2(row.left() + 8.0, row.center().y), egui::Align2::LEFT_CENTER, label, font, ink);
                    if !hint.is_empty() {
                        // `.kbd-hint`, back in the flow at the item's end.
                        let g = painter.layout_no_wrap(hint.clone(), sans(11.0, 400), p.text_faint);
                        let kr = Rect::from_min_max(pos2(row.right() - 8.0 - (g.size().x + 10.0).max(16.0), row.center().y - 8.0), pos2(row.right() - 8.0, row.center().y + 8.0));
                        painter.rect(kr, 3.0, p.bg_panel, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                        painter.galley(kr.center() - g.size() / 2.0, g, p.text_faint);
                    }
                    if resp.clicked() && !disabled {
                        picked = Some(Some(i));
                    }
                }
            }
        }
    });
    // A press outside, as `pointerdown` is: the click that opened the menu
    // is over by then.
    let menu_rect = shown.response.rect;
    let left = ui.input(|i| {
        (i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|o| !menu_rect.contains(o))) || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))
    });
    if picked.is_none() && left {
        picked = Some(None);
    }
    picked
}

/// rename.js's `wireInlineRename`: the heading in `title` takes
/// `.renamable`'s ground under the pointer (it has no transition) and a
/// text cursor; a click turns it into its field (`.input.mono.inline-rename`)
/// in `field`, all of it selected. Enter answers the new name when it is
/// one; Escape or a click away give up. `edit` holds what is typed and
/// whether it opened this frame — the owner starts it for F2, leaves the
/// name unpainted while it is Some, and drops it on its own Escape.
#[allow(clippy::too_many_arguments)]
pub fn inline_rename(ui: &mut Ui, painter: &egui::Painter, p: &Palette, id: egui::Id, title: Rect, field: Rect, name: &str, edit: &mut Option<(String, bool)>) -> Option<String> {
    let fid = id.with("field");
    let Some((text, first)) = edit else {
        let resp = ui.interact(title, id, Sense::click());
        if resp.hovered() {
            painter.rect_filled(title, RADIUS_SM, p.bg_hover);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if resp.clicked() {
            *edit = Some((name.to_string(), true));
        }
        return None;
    };
    if std::mem::take(first) {
        ui.memory_mut(|m| m.request_focus(fid));
        let mut st = egui::TextEdit::load_state(ui.ctx(), fid).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
        st.store(ui.ctx(), fid);
    }
    let resp = input(ui, painter, p, field, fid, text, "", mono(12.0, 400), vec2(9.0, 0.0), true, None);
    if !resp.lost_focus() {
        return None;
    }
    let next = text.trim().to_string();
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    *edit = None;
    (enter && !next.is_empty() && next != name).then_some(next)
}

/// Whether a `suggest` list was on screen last frame: its Escape is
/// Chrome's popup's, which closes it and nothing under it.
pub fn suggesting(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::unique("suggest-open"))).is_some_and(|n| n + 1 >= ctx.cumulative_pass_nr())
}

/// `<input list>` and its `<datalist>`, after the field `resp` in `r`:
/// Chrome's ▾ in the field while it is hovered or focused, and under it
/// the options holding what is typed (case aside), opened by a press in
/// the field, by typing or by ↓, walked by ↑/↓, taken by a click or by
/// Enter, closed by Escape, a press elsewhere or the field left. The list
/// is the app's `menu`, not the engine's popup. Answers whether Enter or
/// Escape was the list's, not the field's: its owner then does nothing
/// with them.
pub fn suggest(ui: &Ui, painter: &egui::Painter, p: &Palette, resp: &Response, r: Rect, text: &mut String, options: &[String]) -> bool {
    if options.is_empty() {
        return false;
    }
    // Memory's word rather than the response's, which a field inside a
    // disabled-looking parent reports unfocused while it is typed in.
    let focused = ui.memory(|m| m.has_focus(resp.id));
    if resp.hovered() || focused {
        // `::-webkit-calendar-picker-indicator`, 7 px wide, in the text's
        // colour, 18 px from the field's end and a little under its middle.
        let (x, y) = (r.right() - 18.0, r.center().y);
        painter.add(egui::Shape::convex_polygon(vec![pos2(x - 3.5, y - 1.7), pos2(x + 3.5, y - 1.7), pos2(x, y + 4.9)], p.text, Stroke::NONE));
    }
    let id = resp.id.with("suggest");
    let list = id.with("list");
    let (mut open, mut hot) = ui.data(|d| (d.get_temp::<bool>(id).unwrap_or(false), d.get_temp::<usize>(list.with("hot"))));
    let needle = text.to_lowercase();
    let shown: Vec<&String> = options.iter().filter(|o| o.to_lowercase().contains(&needle)).collect();
    if resp.changed() {
        (open, hot) = (true, None);
    }
    let (down, up, enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    let visible = open && !shown.is_empty();
    if visible {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("suggest-open"), pass));
    }
    if focused && down {
        hot = if visible { Some(hot.map_or(0, |h| (h + 1).min(shown.len() - 1))) } else { None };
        open = true;
    }
    if visible && up {
        hot = hot.and_then(|h| h.checked_sub(1));
    }
    let mut took = None;
    let mut keys = false;
    if visible && resp.lost_focus() && esc {
        (open, keys) = (false, true);
    }
    if visible && resp.lost_focus() && enter && let Some(h) = hot.filter(|h| *h < shown.len()) {
        (took, keys) = (Some(h), true);
    }
    if visible && took.is_none() && open {
        let entries: Vec<Entry> = shown.iter().map(|o| Entry::item(o.as_str())).collect();
        match menu(ui, p, list, r.left_bottom() + vec2(0.0, 4.0), &entries) {
            Some(Some(i)) => took = Some(i),
            Some(None) => open = false,
            None => {}
        }
    }
    if let Some(i) = took {
        *text = shown[i].clone();
        (open, hot) = (false, None);
        ui.memory_mut(|m| m.request_focus(resp.id));
        // The caret after what was taken, as Chrome leaves it.
        let mut st = egui::TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(text.chars().count()))));
        st.store(ui.ctx(), resp.id);
    } else if keys {
        ui.memory_mut(|m| m.request_focus(resp.id));
    } else if ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|o| r.contains(o))) {
        open = true;
    } else if !focused && !ui.input(|i| i.pointer.any_down()) {
        (open, hot) = (false, None);
    }
    ui.data_mut(|d| {
        d.insert_temp(id, open);
        match hot {
            Some(h) => {
                d.insert_temp(list.with("hot"), h);
            }
            None => d.remove::<usize>(list.with("hot")),
        }
    });
    keys
}
