//! The change of theme as a circle growing from the
//! theme button, the new theme inside it and the old one outside, over
//! 450 ms. The old side is the last
//! frame drawn in the old theme, read back from the GPU, a still for the
//! length of the circle.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, epaint::Mesh, pos2, vec2};

use super::kit;

const DUR: f64 = 0.45;

pub struct Wipe {
    at: Pos2,
    /// The old frame, once the integration has read it.
    shot: Arc<Mutex<Option<Arc<ColorImage>>>>,
    run: Option<(TextureHandle, f64)>,
    /// The circle running when this one was asked for, still painted until
    /// this one's picture, which holds it, comes in.
    before: Option<Box<Wipe>>,
}

impl Wipe {
    /// Asks for the frame on screen, the old theme's; the theme changes
    /// once it is in (`ready`).
    pub fn start(ctx: &egui::Context, at: Pos2, before: Option<Wipe>) -> Wipe {
        let shot = Arc::new(Mutex::new(None));
        let (into, again) = (shot.clone(), ctx.clone());
        ctx.request_screenshot(move |img| {
            *into.lock().unwrap_or_else(|e| e.into_inner()) = Some(img);
            again.request_repaint();
        });
        Wipe { at, shot, run: None, before: before.map(Box::new) }
    }

    /// True on the frame the old picture comes in: the time to change the
    /// theme, under it.
    pub fn ready(&mut self, ctx: &egui::Context) -> bool {
        if self.run.is_some() {
            return false;
        }
        let Some(img) = self.shot.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        let tex = ctx.load_texture("theme-wipe", Arc::unwrap_or_clone(img), egui::TextureOptions::LINEAR);
        self.run = Some((tex, ctx.input(|i| i.time)));
        self.before = None;
        true
    }

    /// Asked for, its picture not in yet.
    pub fn waiting(&self) -> bool {
        self.run.is_none()
    }

    /// Lays the old theme over the frame, outside the circle; false once
    /// the circle has covered the window.
    pub fn paint(&self, ctx: &egui::Context) -> bool {
        let Some((tex, since)) = &self.run else {
            self.before.as_ref().map(|b| b.paint(ctx));
            return true;
        };
        let t = ((ctx.input(|i| i.time) - since) / DUR) as f32;
        if t >= 1.0 {
            return false;
        }
        ctx.request_repaint();
        let full = ctx.content_rect();
        let c = self.at;
        let far = vec2((c.x - full.left()).max(full.right() - c.x), (c.y - full.top()).max(full.bottom() - c.y)).length();
        let r = far * kit::bezier(0.3, 0.0, 0.2, 1.0, t);
        // Around the centre, the circle's edge (half a pixel either side,
        // as a mask has it) and the window's on each ray; the corners
        // among the rays, so that the edge of the window is followed.
        let edge = |d: egui::Vec2| {
            let sx = if d.x > 0.0 { (full.right() - c.x) / d.x } else if d.x < 0.0 { (full.left() - c.x) / d.x } else { f32::INFINITY };
            let sy = if d.y > 0.0 { (full.bottom() - c.y) / d.y } else if d.y < 0.0 { (full.top() - c.y) / d.y } else { f32::INFINITY };
            sx.min(sy)
        };
        let mut angles: Vec<f32> = (0..360).map(|i| i as f32 / 360.0 * std::f32::consts::TAU).collect();
        angles.extend([full.left_top(), full.right_top(), full.right_bottom(), full.left_bottom()].map(|k| (k - c).angle().rem_euclid(std::f32::consts::TAU)));
        angles.sort_by(f32::total_cmp);
        let half = 0.5 / ctx.pixels_per_point();
        let uv = |p: Pos2| pos2((p.x - full.left()) / full.width(), (p.y - full.top()) / full.height());
        let mut mesh = Mesh::with_texture(tex.id());
        for &a in &angles {
            let d = vec2(a.cos(), a.sin());
            let out = edge(d);
            for (k, colour) in [(r - half, Color32::TRANSPARENT), (r + half, Color32::WHITE), (out, Color32::WHITE)] {
                let p = c + d * k.min(out);
                mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: uv(p), color: colour });
            }
        }
        let n = angles.len() as u32;
        for i in 0..n {
            let (a, b) = (i * 3, ((i + 1) % n) * 3);
            for ring in 0..2 {
                mesh.add_triangle(a + ring, b + ring, b + ring + 1);
                mesh.add_triangle(a + ring, b + ring + 1, a + ring + 1);
            }
        }
        // Over everything, popups and toasts included: they are in the picture.
        ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, egui::Id::unique("theme-wipe"))).with_clip_rect(full).add(mesh);
        true
    }
}

/// Where the circle starts in `island` drawn at `at`: the centre of item `i`.
pub fn centre(ui: &egui::Ui, at: Rect, items: &[kit::Item], i: usize) -> Pos2 {
    let x = at.left() + 4.0 + items[..i].iter().map(|it| it.width(ui) + 2.0).sum::<f32>() + items[i].width(ui) / 2.0;
    pos2(x, at.center().y)
}
