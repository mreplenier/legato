//! The two themes, their colours, and the fonts the window embeds.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};

/// The colours the interface paints with.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub bg_panel: Color32,
    pub bg_elevated: Color32,
    pub bg_hover: Color32,
    pub bg_active: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub danger: Color32,
    pub warn: Color32,
    pub ok: Color32,
    pub edge: Color32,
    pub edge_dim: Color32,
    pub syn_comment: Color32,
    pub syn_string: Color32,
    pub syn_keyword: Color32,
    pub syn_number: Color32,
    pub syn_func: Color32,
    pub node_dataset: Color32,
    pub node_recipe: Color32,
    pub node_folder: Color32,
    pub node_model: Color32,
    pub node_streaming: Color32,
    pub node_unknown: Color32,
    pub card_edge: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const fn white(a: f32) -> Color32 {
    let v = (a * 255.0) as u8;
    Color32::from_rgba_premultiplied(v, v, v, v)
}

const fn black(a: f32) -> Color32 {
    Color32::from_rgba_premultiplied(0, 0, 0, (a * 255.0) as u8)
}

pub const DARK: Palette = Palette {
    dark: true,
    bg: rgb(0x0e0f11),
    bg_panel: rgb(0x1a1b1f),
    bg_elevated: rgb(0x232429),
    bg_hover: rgb(0x2b2c32),
    bg_active: rgb(0x34353c),
    border: white(0.09),
    border_strong: white(0.16),
    text: rgb(0xececef),
    text_dim: rgb(0x9b9fa8),
    text_faint: rgb(0x71757e),
    accent: rgb(0x7262e6),
    accent_soft: Color32::from_rgba_premultiplied(18, 16, 37, 41),
    danger: rgb(0xe5484d),
    warn: rgb(0xecb24f),
    ok: rgb(0x4cc9a6),
    edge: white(0.12),
    edge_dim: white(0.06),
    syn_comment: rgb(0x6b7078),
    syn_string: rgb(0x4cc9a6),
    syn_keyword: rgb(0xa48bf0),
    syn_number: rgb(0xecb24f),
    syn_func: rgb(0x5b9bff),
    node_dataset: rgb(0x5b9bff),
    node_recipe: rgb(0xecb24f),
    node_folder: rgb(0xa48bf0),
    node_model: rgb(0x4cc9a6),
    node_streaming: rgb(0xef7a9a),
    node_unknown: rgb(0x9b9fa8),
    card_edge: white(0.12),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    bg: rgb(0xfafafa),
    bg_panel: rgb(0xffffff),
    bg_elevated: rgb(0xffffff),
    bg_hover: rgb(0xf0f1f4),
    bg_active: rgb(0xe5e7eb),
    border: black(0.09),
    border_strong: black(0.17),
    text: rgb(0x16181d),
    text_dim: rgb(0x5f636b),
    text_faint: rgb(0x70757e),
    accent: rgb(0x5c49c9),
    accent_soft: Color32::from_rgba_premultiplied(9, 7, 20, 26),
    danger: rgb(0xc62b30),
    warn: rgb(0x9a6a10),
    ok: rgb(0x157560),
    edge: black(0.16),
    edge_dim: black(0.07),
    syn_comment: rgb(0x757a83),
    syn_string: rgb(0x10715c),
    syn_keyword: rgb(0x6b45bd),
    syn_number: rgb(0x9a6a10),
    syn_func: rgb(0x2160c4),
    node_dataset: rgb(0x2563c9),
    node_recipe: rgb(0xb3730f),
    node_folder: rgb(0x6f48c4),
    node_model: rgb(0x157560),
    node_streaming: rgb(0xc23a62),
    node_unknown: rgb(0x6b7078),
    card_edge: black(0.10),
};

impl Palette {
    /// The colour of an object of the flow, by the kind the server names.
    pub fn kind(&self, kind: &str) -> Color32 {
        match kind {
            "dataset" => self.node_dataset,
            "recipe" => self.node_recipe,
            "managed_folder" => self.node_folder,
            "saved_model" | "model_evaluation_store" => self.node_model,
            "streaming_endpoint" => self.node_streaming,
            _ => self.node_unknown,
        }
    }

    /// egui's own widgets, in these colours.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = self.bg;
        v.window_fill = self.bg_elevated;
        v.extreme_bg_color = self.bg_panel;
        v.faint_bg_color = self.bg_hover;
        v.override_text_color = Some(self.text);
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = self.accent_soft;
        v.selection.stroke.color = self.accent;
        v.window_stroke.color = self.border;
        for (w, fill) in [
            (&mut v.widgets.noninteractive, self.bg_panel),
            (&mut v.widgets.inactive, self.bg_elevated),
            (&mut v.widgets.hovered, self.bg_hover),
            (&mut v.widgets.active, self.bg_active),
            (&mut v.widgets.open, self.bg_active),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke.color = self.border;
            w.fg_stroke.color = self.text;
        }
        v.widgets.noninteractive.bg_stroke.color = self.border;
        ctx.set_visuals(v);
    }
}

/// The weights the interface asks of Inter, each its own family: egui picks a face
/// per family, and a variable font gives one per weight with its `wght` axis.
const SANS_WEIGHTS: [u16; 7] = [400, 450, 500, 550, 600, 650, 700];
const MONO_WEIGHTS: [u16; 4] = [400, 500, 600, 700];

const INTER: &[u8] = include_bytes!("fonts/Inter.ttf");
const MONO: &[u8] = include_bytes!("fonts/JetBrainsMono-latin.ttf");
const MONO_EXT: &[u8] = include_bytes!("fonts/JetBrainsMono-latin-ext.ttf");

/// Inter's optical sizes registered: the `opsz` axis follows the size
/// of the text, which draws a 34 px title
/// tighter than the 14 px design scaled up.
const SANS_OPSZ: [u16; 3] = [14, 24, 32];

/// Inter at `weight` (the nearest of those registered), as `font-weight` says,
/// in the optical size nearest to `size`.
pub fn sans(size: f32, weight: u16) -> FontId {
    let opsz = nearest(&SANS_OPSZ, size.clamp(14.0, 32.0).round() as u16);
    FontId::new(size, FontFamily::Name(format!("sans{}@{opsz}", nearest(&SANS_WEIGHTS, weight)).into()))
}

/// JetBrains Mono at `weight`.
pub fn mono(size: f32, weight: u16) -> FontId {
    FontId::new(size, FontFamily::Name(format!("mono{}", nearest(&MONO_WEIGHTS, weight)).into()))
}

/// Inter as the flow's canvas draws it: at its default optical size, the
/// canvas leaving the axis alone, and unhinted, so that a name the zoom
/// scales keeps its shapes from one size to the next — hinted, its stems
/// were fitted to the pixels anew at each size and its weight flickered.
pub fn canvas_sans(size: f32, weight: u16) -> FontId {
    FontId::new(size, FontFamily::Name(format!("sans{}@flat", nearest(&SANS_WEIGHTS, weight)).into()))
}

/// JetBrains Mono as the canvas draws it, unhinted (`canvas_sans`).
pub fn canvas_mono(size: f32, weight: u16) -> FontId {
    FontId::new(size, FontFamily::Name(format!("mono{}@flat", nearest(&MONO_WEIGHTS, weight)).into()))
}

fn nearest(of: &[u16], w: u16) -> u16 {
    *of.iter().min_by_key(|&&x| x.abs_diff(w)).unwrap()
}

/// Inter for the interface and JetBrains Mono for names and code,
/// converted to TTF, which egui reads, from their woff2 files.
pub fn fonts(ctx: &egui::Context) {
    let mut f = FontDefinitions::empty();
    let face = |bytes: &'static [u8], axes: &[(&[u8; 4], f32)]| {
        let tweak = egui::epaint::text::FontTweak { coords: egui::epaint::text::VariationCoords::new(axes.iter().copied()), ..Default::default() };
        std::sync::Arc::new(FontData::from_static(bytes).tweak(tweak))
    };
    let flat = |bytes: &'static [u8], axes: &[(&[u8; 4], f32)]| {
        let tweak = egui::epaint::text::FontTweak { coords: egui::epaint::text::VariationCoords::new(axes.iter().copied()), hinting: Some(false), ..Default::default() };
        std::sync::Arc::new(FontData::from_static(bytes).tweak(tweak))
    };
    for w in SANS_WEIGHTS {
        for o in SANS_OPSZ {
            f.font_data.insert(format!("Inter{w}@{o}"), face(INTER, &[(b"wght", w as f32), (b"opsz", o as f32)]));
            f.families.insert(FontFamily::Name(format!("sans{w}@{o}").into()), vec![format!("Inter{w}@{o}"), "Mono400".into(), "MonoExt".into()]);
        }
    }
    for w in SANS_WEIGHTS {
        f.font_data.insert(format!("Inter{w}@flat"), flat(INTER, &[(b"wght", w as f32), (b"opsz", 14.0)]));
        f.families.insert(FontFamily::Name(format!("sans{w}@flat").into()), vec![format!("Inter{w}@flat"), "Mono400".into(), "MonoExt".into()]);
    }
    for w in MONO_WEIGHTS {
        f.font_data.insert(format!("Mono{w}@flat"), flat(MONO, &[(b"wght", w as f32)]));
        f.families.insert(FontFamily::Name(format!("mono{w}@flat").into()), vec![format!("Mono{w}@flat"), "MonoExt".into(), "Inter400@14".into()]);
    }
    for w in MONO_WEIGHTS {
        f.font_data.insert(format!("Mono{w}"), face(MONO, &[(b"wght", w as f32)]));
        f.families.insert(FontFamily::Name(format!("mono{w}").into()), vec![format!("Mono{w}"), "MonoExt".into(), "Inter400@14".into()]);
    }
    f.font_data.insert("MonoExt".into(), face(MONO_EXT, &[(b"wght", 400.0)]));
    f.families.insert(FontFamily::Proportional, vec!["Inter400@14".into(), "Mono400".into(), "MonoExt".into()]);
    f.families.insert(FontFamily::Monospace, vec!["Mono400".into(), "MonoExt".into(), "Inter400@14".into()]);
    ctx.set_fonts(f);
    ctx.all_styles_mut(|s| {
        use egui::TextStyle;
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Heading, FontId::proportional(24.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same words, in the same faces and weights, measure what they
    /// were recorded at (2026-11-17, with OpenType shaping): a layout sized
    /// on those widths fits here, and the weights are applied.
    /// Within a pixel and a quarter: egui does no OpenType shaping, so Inter's
    /// contextual kerning is missing — about a pixel
    /// over a short phrase.
    #[test]
    fn text_measures_as_recorded() {
        let ctx = egui::Context::default();
        fonts(&ctx);
        ctx.begin_pass(egui::RawInput::default());
        let cases = [
            (sans(13.0, 400), "Comparer", 61.217),
            (sans(13.0, 450), "Comparer", 61.568),
            (sans(13.0, 600), "Comparer", 62.627),
            (sans(13.0, 450), "Changements", 85.940),
            (mono(12.0, 500), "contrats_enrichis", 122.401),
            (sans(13.0, 550), "SINISTRES", 67.014),
            (sans(13.0, 600), "Référentiels", 75.166),
            (sans(12.0, 400), "Périmé", 39.2),
            (sans(12.0, 400), "Build en échec", 82.7),
            (sans(12.0, 400), "Jamais construit", 92.1),
            (sans(12.0, 400), "En construction", 87.5),
            (sans(34.0, 650), "Bonjour, Mathieu Eplenier", 396.229),
        ];
        for (font, text, recorded) in cases {
            let w = ctx.fonts_mut(|f| f.layout_no_wrap(text.into(), font.clone(), Color32::WHITE).size().x);
            assert!((w - recorded).abs() < 1.25, "{text} at {font:?}: {w} here, {recorded} recorded");
        }
    }
}


/// The faces the interface draws in, by how often: their glyphs are drawn
/// into the atlas the first time a text needs them, and the palette or the
/// settings opening for the first time paid ~20 ms for theirs, a frame of
/// their animation lost.
const WARM: &[(bool, f32, u16)] = &[
    (false, 12.0, 400), (false, 11.0, 400), (false, 13.0, 400), (false, 12.0, 500), (false, 12.0, 450),
    (false, 13.0, 500), (false, 12.0, 550), (false, 13.0, 550), (false, 13.0, 450), (false, 14.0, 400),
    (false, 14.0, 550), (false, 11.0, 450), (false, 14.0, 600), (false, 13.0, 600), (false, 11.0, 550),
    (false, 11.0, 500), (false, 12.0, 600), (false, 14.0, 500), (true, 12.0, 400), (true, 11.0, 400),
    (true, 13.0, 400), (true, 12.0, 500), (true, 10.5, 400), (true, 11.0, 500),
];

const WARM_TEXT: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~\
àâäçéèêëîïôöùûüÿœæÀÂÄÇÉÈÊËÎÏÔÖÙÛÜŸŒÆ«»·…—–’‘“”→←↑↓⇧↵×✓•";

/// Glyphs drawn into the atlas at a time, ~1 ms, and the time given to
/// them a frame: a face at once cost up to 16 ms, and the animation it fell
/// into lost a frame.
const WARM_STEP: usize = 16;
const WARM_BUDGET: std::time::Duration = std::time::Duration::from_millis(2);

/// Draws the next glyphs of `WARM` into the atlas, for a couple of ms, and
/// comes back for the rest 50 ms later, frames coming or not; answers where
/// it is at.
pub fn warm(ctx: &egui::Context, mut at: usize) -> usize {
    let per_face = WARM_TEXT.chars().count().div_ceil(WARM_STEP);
    let start = std::time::Instant::now();
    while start.elapsed() < WARM_BUDGET {
        let Some(&(is_mono, size, weight)) = WARM.get(at / per_face) else { return at };
        let font = if is_mono { mono(size, weight) } else { sans(size, weight) };
        let glyphs: String = WARM_TEXT.chars().skip(at % per_face * WARM_STEP).take(WARM_STEP).collect();
        ctx.fonts_mut(|f| f.layout_no_wrap(glyphs, font, egui::Color32::WHITE));
        at += 1;
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
    at
}


