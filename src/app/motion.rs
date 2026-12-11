//! motion.js's seat morph, natively. The right-hand seat is one panel that
//! changes shape: the inspector is its resting form, the recipe editor what
//! it turns into. Swapped outright, one vanished and another appeared and
//! the eye lost the object it was reading; morphed, the box grows to its new
//! size and the object's name and badge travel to where the next form writes
//! them. The curves and lengths are app.css's (search `seat`), and so are its
//! blurs (`blur.rs`).
//!
//! The page captures pictures of both panels; here both are drawn live, the
//! one leaving from a copy kept for the length of the morph, and what each
//! paints is moved, faded and clipped as its picture would be.

use eframe::egui::{self, Rect, Ui, Vec2, emath::TSTransform, epaint::ClippedShape, layers::ShapeIdx, vec2};

use super::blur;
use super::kit::{self, Head};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// From an empty seat: `morph-open`, in from 14 px to the right.
    Open,
    /// To another panel, of another size: the box changes shape, the old
    /// contents go first (`morph-out`), the new come in late (`morph-in`),
    /// the head travels.
    Shape,
    /// The same panel with other contents: a crossfade of 170 ms.
    Swap,
    /// To an empty seat: `seat-close`, the opening backwards.
    Close,
}

pub struct Morph {
    pub kind: Kind,
    /// The panel left, where it was.
    pub from: Rect,
    since: f64,
}

/// How a panel's picture shows on a frame of the morph.
#[derive(Clone, Copy)]
pub struct Look {
    pub opacity: f32,
    pub shift: Vec2,
    /// In the panel's own place, before the shift.
    pub clip: Option<Rect>,
    /// `filter: blur()`, in points.
    pub blur: f32,
}

pub const STILL: Look = Look { opacity: 1.0, shift: Vec2::ZERO, clip: None, blur: 0.0 };

/// `morph-out`: 4 px of blur as the picture fades out.
pub fn out(opacity: f32) -> f32 {
    4.0 * (1.0 - opacity)
}

/// `morph-in`, `morph-open`, `rise`, `console-up`: out of 8 px as it fades in.
pub fn into(opacity: f32) -> f32 {
    8.0 * (1.0 - opacity)
}

/// A `pop`'s blur: `morph-out` on the picture leaving, `morph-in` on the
/// one arriving — the island leaves on the way out and comes back on the
/// way back.
pub fn pop_blur(closing: bool, island: bool, opacity: f32) -> f32 {
    if closing == island { into(opacity) } else { out(opacity) }
}

impl Morph {
    pub fn new(kind: Kind, from: Rect, now: f64) -> Morph {
        Morph { kind, from, since: now }
    }

    fn dur(&self) -> f32 {
        match self.kind {
            // `:root[data-morph="swap"] { --dur-morph: 170ms }`.
            Kind::Swap => 0.17,
            Kind::Close => kit::DUR_MORPH * 0.7,
            _ => kit::DUR_MORPH,
        }
    }

    /// Seconds in, and a repaint asked for while it runs.
    fn elapsed(&self, ui: &Ui) -> f32 {
        let t = (ui.input(|i| i.time) - self.since) as f32;
        if t < self.dur() {
            ui.ctx().request_repaint();
        }
        t
    }

    /// Done at once under reduced motion: the page then swaps the panels
    /// without its morph.
    pub fn done(&self, now: f64) -> bool {
        kit::still() || (now - self.since) as f32 >= self.dur()
    }

    /// Where the box is, when there is one: from the panel left to `to`.
    pub fn boxed(&self, ui: &Ui, to: Rect) -> Option<Rect> {
        (self.kind == Kind::Shape).then(|| self.from.lerp_towards(&to, kit::ease_morph(self.elapsed(ui) / self.dur())))
    }

    /// How the panel leaving shows.
    pub fn old(&self, ui: &Ui, to: Rect) -> Look {
        let t = self.elapsed(ui);
        let d = self.dur();
        match self.kind {
            Kind::Shape => {
                let b = self.boxed(ui, to).unwrap_or(to);
                let gone = 1.0 - kit::ease(t / (d * 0.3));
                Look { opacity: gone, shift: b.min - self.from.min, clip: Some(Rect::from_min_size(self.from.min, b.size())), blur: out(gone) }
            }
            Kind::Swap => Look { opacity: 1.0 - (t / d).clamp(0.0, 1.0), ..STILL },
            Kind::Close => {
                let e = kit::ease(t / d);
                Look { opacity: 1.0 - e, shift: vec2(14.0 * e, 0.0), clip: None, blur: 6.0 * e }
            }
            Kind::Open => Look { opacity: 0.0, ..STILL },
        }
    }

    /// How the panel arriving, at `to`, shows.
    pub fn new_look(&self, ui: &Ui, to: Rect) -> Look {
        let t = self.elapsed(ui);
        let d = self.dur();
        match self.kind {
            Kind::Shape => {
                let b = self.boxed(ui, to).unwrap_or(to);
                let e = kit::ease((t - d * 0.15) / (d * 0.5));
                Look { opacity: e, shift: b.min - to.min, clip: Some(Rect::from_min_size(to.min, b.size())), blur: into(e) }
            }
            Kind::Swap => Look { opacity: (t / d).clamp(0.0, 1.0), ..STILL },
            Kind::Open => {
                let e = kit::ease_morph(t / d);
                Look { opacity: e, shift: vec2(14.0 * (1.0 - e), 0.0), clip: None, blur: into(e) }
            }
            Kind::Close => STILL,
        }
    }

    /// `seat-title` and `seat-kind`: the badge and the name of the panel
    /// left travel to where the new one writes them, each picture as wide
    /// as the group, the old fading out as the new fades in.
    pub fn heads(&self, ui: &Ui, old: &Head, new: &Head) {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("seat-heads")));
        let t = (self.elapsed(ui) / self.dur()).clamp(0.0, 1.0);
        let at = kit::ease_morph(t);
        // The pictures' own fade: the UA's, over the group's length, eased.
        let fade = kit::bezier(0.25, 0.1, 0.25, 1.0, t);
        let mut gone = painter.clone();
        gone.multiply_opacity(1.0 - fade);
        let mut come = painter.clone();
        come.multiply_opacity(fade);
        match (&old.badge, &new.badge) {
            (Some((a, ba)), Some((b, bb))) => {
                let (wa, wb) = (ba.width(&painter), bb.width(&painter));
                let w = wa + (wb - wa) * at;
                let pos = a.lerp(*b, at);
                ba.paint(&gone, pos, w / wa);
                bb.paint(&come, pos, w / wb);
            }
            (Some((a, ba)), None) => {
                ba.paint(&gone, *a, 1.0);
            }
            (None, Some((b, bb))) => {
                bb.paint(&come, *b, 1.0);
            }
            (None, None) => {}
        }
        let (wa, wb) = (old.name_width(&painter).max(1.0), new.name_width(&painter).max(1.0));
        let w = wa + (wb - wa) * at;
        let pos = old.name.0.lerp(new.name.0, at);
        old.paint_name(&gone, pos, w / wa);
        new.paint_name(&come, pos, w / wb);
    }
}

/// `morphPop`: an island of the top bar growing into the panel it opens,
/// or the panel folding back into it, `t` seconds in
/// (`::view-transition-*(pop)`). Answers the box, and how much of the
/// island's picture and of the panel's shows in it.
pub fn pop(opening: bool, t: f32, island: Rect, panel: Rect) -> (Rect, f32, f32) {
    let d = kit::DUR_MORPH;
    // Under reduced motion the page skips the morph: the end, at once.
    let t = if kit::still() { d } else { t };
    if opening {
        (island.lerp_towards(&panel, kit::ease_morph(t / d)), 1.0 - kit::ease(t / (d * 0.15)), kit::ease((t - d * 0.2) / (d * 0.5)))
    } else {
        (panel.lerp_towards(&island, kit::bezier(0.25, 1.0, 0.5, 1.0, t / d)), kit::ease((t - d * 0.7) / (d * 0.25)), 1.0 - kit::ease(t / (d * 0.45)))
    }
}

/// A panel drawn as its picture is: begun before it paints, ended after.
pub struct Picture {
    painted: Painted,
    opacity: f32,
    clip: Rect,
}

pub fn begin(ui: &mut Ui, look: Look) -> Picture {
    let (opacity, clip) = (ui.opacity(), ui.clip_rect());
    let painted = painted(ui.ctx(), ui.layer_id(), look, look.clip.map_or(clip, |c| c.intersect(clip)));
    ui.multiply_opacity(painted.fade());
    ui.set_clip_rect(painted.clip);
    Picture { painted, opacity, clip }
}

/// Blurs and moves what the panel painted since `begin`, and puts the Ui
/// back.
pub fn end(ui: &mut Ui, pic: Picture) {
    pic.painted.end(ui.ctx());
    ui.set_opacity(pic.opacity);
    ui.set_clip_rect(pic.clip);
}

/// A picture painted straight on a layer, by painters rather than a Ui:
/// what `layer` holds from here on, until `end`.
pub struct Painted {
    layer: egui::LayerId,
    start: ShapeIdx,
    look: Look,
    /// The picture's box (the transition group's `overflow: clip`), before
    /// the shift.
    clip: Rect,
    /// Drawn sharp and whole, then blurred and faded as one picture: faded
    /// shape by shape, what overlaps would show through.
    blurred: bool,
}

pub fn painted(ctx: &egui::Context, layer: egui::LayerId, look: Look, clip: Rect) -> Painted {
    let start = ctx.graphics(|g| g.get(layer).map_or(ShapeIdx(0), |l| l.next_idx()));
    // Under a quarter of a pixel, a blur is not seen.
    let blurred = look.blur * ctx.pixels_per_point() >= 0.25 && look.opacity > 0.0 && blur::ready();
    Painted { layer, start, look, clip, blurred }
}

impl Painted {
    /// What the picture's painters fade by.
    pub fn fade(&self) -> f32 {
        if self.blurred { 1.0 } else { self.look.opacity }
    }

    pub fn end(self, ctx: &egui::Context) {
        let Painted { layer, start, look, clip, blurred } = self;
        if blurred {
            let shapes = ctx.graphics_mut(|g| {
                let list = g.entry(layer);
                (start.0..list.next_idx().0)
                    .map(|i| {
                        let mut taken = None;
                        list.mutate_shape(ShapeIdx(i), |c| taken = Some(std::mem::replace(c, ClippedShape::new(c.clip_rect, egui::Shape::Noop))));
                        taken.unwrap()
                    })
                    .collect::<Vec<_>>()
            });
            if !shapes.is_empty()
                && let Some(one) = blur::picture(ctx, shapes, look.blur, look.opacity, clip)
            {
                ctx.graphics_mut(|g| g.entry(layer).set(start, one.clip_rect, one.shape));
            }
        }
        if look.shift != Vec2::ZERO {
            ctx.graphics_mut(|g| {
                let list = g.entry(layer);
                let end = list.next_idx();
                list.transform_range(start, end, TSTransform::from_translation(look.shift));
            });
        }
    }
}
