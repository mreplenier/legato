//! The window's rounded corners. It has no system title bar, and each system
//! rounds it its own way, as the Go host did (internal/window):
//! - macOS: a titled window under a transparent, empty title bar whose three
//!   buttons are hidden (ours are in the top bar); the system rounds it,
//!   shadows it and resizes it.
//! - Windows 11: DWM is asked to round the window, and its border takes the
//!   theme's the ground so that the frame does not announce itself.
//! - Linux: nothing frames an undecorated window (GTK did, 10 px, for the Go
//!   one), so the window is transparent and its four corners are cut out of
//!   what egui drew, on the GPU, at the end of each frame. Not while it fills
//!   the screen (maximized, fullscreen).

use eframe::egui::{self, Rect, vec2};
use eframe::{egui_wgpu, wgpu};

use super::theme::Palette;

/// GTK's radius in the Go window, which Windows 11 (8 px) and macOS (≈10 px)
/// come close to.
const RADIUS: f32 = 10.0;

/// Whether the corners are ours to cut.
const CUT: bool = !cfg!(any(windows, target_os = "macos"));

/// The window as each system frames it.
pub fn viewport(b: egui::ViewportBuilder) -> egui::ViewportBuilder {
    if cfg!(target_os = "macos") {
        return b.with_decorations(true).with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false).with_titlebar_buttons_shown(false);
    }
    b.with_decorations(false).with_transparent(CUT)
}

/// Whether the window's edges are ours to resize from: macOS keeps its own.
pub const OWN_EDGES: bool = !cfg!(target_os = "macos");

struct Pipeline(wgpu::RenderPipeline);

/// Readies the cut on the window's GPU.
pub fn install(rs: Option<&egui_wgpu::RenderState>) {
    let Some(rs) = rs.filter(|_| CUT) else { return };
    let module = rs.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("corners"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    // What is drawn is multiplied by the coverage: premultiplied, the
    // corner's pixels go to transparent black, its edge in between.
    let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::SrcAlpha, operation: wgpu::BlendOperation::Add };
    let pipeline = rs.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("corners"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::ColorTargetState { format: rs.target_format, blend: Some(wgpu::BlendState { color: keep, alpha: keep }), write_mask: wgpu::ColorWrites::ALL })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    rs.renderer.write().callback_resources.insert(Pipeline(pipeline));
}

/// One corner: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
struct Cut(u32);

impl egui_wgpu::CallbackTrait for Cut {
    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, res: &egui_wgpu::CallbackResources) {
        if let Some(Pipeline(p)) = res.get() {
            pass.set_pipeline(p);
            pass.draw(0..3, self.0..self.0 + 1);
        }
    }
}

/// Rounds the frame being drawn; on Windows, recolours DWM's border when the
/// theme changes.
pub fn frame(ctx: &egui::Context, frame: &eframe::Frame, p: &Palette) {
    #[cfg(windows)]
    dwm(frame, p);
    let _ = (frame, p);
    let (full, filled) = ctx.input(|i| (i.content_rect(), i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)));
    if !CUT || filled {
        return;
    }
    // Over everything, the theme's wipe included.
    let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("corners"));
    ctx.move_to_top(layer);
    let painter = ctx.layer_painter(layer);
    let side = vec2(RADIUS, RADIUS);
    for (c, at) in [full.left_top(), full.right_top() - vec2(RADIUS, 0.0), full.left_bottom() - vec2(0.0, RADIUS), full.right_bottom() - side].into_iter().enumerate() {
        painter.add(egui_wgpu::Callback::new_paint_callback(Rect::from_min_size(at, side), Cut(c as u32)));
    }
}

/// A triangle over the corner's square, (0, 0) at the window's corner; past
/// the quarter circle the coverage is 0, along it the pixel's share.
const SHADER: &str = r"
struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) c: u32) -> Out {
    let p = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
    var o: Out;
    o.pos = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    o.uv = select(p, 1.0 - p, vec2<bool>((c & 1u) != 0u, (c & 2u) != 0u));
    return o;
}

@fragment fn fs(i: Out) -> @location(0) vec4<f32> {
    let d = length(vec2<f32>(1.0) - i.uv);
    return vec4<f32>(0.0, 0.0, 0.0, clamp((1.0 - d) / fwidth(d) + 0.5, 0.0, 1.0));
}
";

/// DWM's round corners and border, in the theme's colours: set again when
/// the theme changes.
#[cfg(windows)]
fn dwm(frame: &eframe::Frame, p: &Palette) {
    use std::sync::atomic::{AtomicU8, Ordering};
    use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    // 0 before the first frame, then the theme last set: 1 light, 2 dark.
    static SET: AtomicU8 = AtomicU8::new(0);
    let theme = 1 + p.dark as u8;
    if SET.swap(theme, Ordering::Relaxed) == theme {
        return;
    }
    let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|h| h.as_raw()) else { return };
    let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    // Each on its own: an attribute this build of Windows does not know
    // fails alone. Dark mode first, it decides the system menu's glyphs.
    let set = |attr: i32, v: u32| unsafe { DwmSetWindowAttribute(hwnd, attr as u32, (&v as *const u32).cast(), 4) };
    let [r, g, b, _] = p.bg.to_array();
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, p.dark as u32);
    set(DWMWA_BORDER_COLOR, u32::from_le_bytes([r, g, b, 0]));
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
}
