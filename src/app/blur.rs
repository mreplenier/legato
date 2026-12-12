//! `filter: blur()`, natively. egui has no blur, so a picture to blur is
//! tessellated as egui would draw it, rendered by egui's own renderer into a
//! texture of its own, blurred there in two Gaussian passes (across, then
//! down, `blur(n)` being a deviation of n px), and put back in its layer as
//! one textured rectangle, faded as a whole.
//! The same passes make the glass of the floating surfaces (`backdrop`):
//! what egui will composite under a surface, drawn ahead of time, blurred,
//! saturated, and laid as the surface's fill.
//!
//! Glyphs laid out for the first time on the frame itself are not in the GPU
//! atlas yet when the picture is rendered, so they are missing from it on that
//! frame. A picture blurs while it comes out of nothing or goes into it, and
//! that first frame is the one where it barely shows.

use std::sync::{Mutex, OnceLock};

use eframe::egui::{self, Color32, Rect, Shape, epaint::{ClippedShape, Mesh}, emath::TSTransform, pos2, vec2};
use eframe::{egui_wgpu, wgpu};

static GPU: OnceLock<Mutex<Gpu>> = OnceLock::new();

const SHADER: &str = r"
struct Params { dir: vec2<i32>, size: vec2<i32>, sigma: f32, saturate: f32, clamp: u32 };
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> p: Params;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let at = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(at * 2.0 - 1.0, 0.0, 1.0);
}

// Premultiplied, in the framebuffer's gamma space; what lies
// outside the picture is transparent, or the edge for a backdrop. Then
// `saturate()`, its matrix being linear.
@fragment fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(at.xy);
    let r = i32(ceil(p.sigma * 3.0));
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = -r; k <= r; k++) {
        let w = exp(-f32(k * k) / (2.0 * p.sigma * p.sigma));
        total += w;
        let q = c + p.dir * k;
        if p.clamp == 1u {
            sum += w * textureLoad(src, clamp(q, vec2<i32>(0), p.size - 1), 0);
        } else if all(q >= vec2<i32>(0)) && all(q < p.size) {
            sum += w * textureLoad(src, q, 0);
        }
    }
    let o = sum / total;
    let grey = vec3<f32>(dot(o.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
    return vec4<f32>(clamp(mix(grey, o.rgb, p.saturate), vec3<f32>(0.0), vec3<f32>(o.a)), o.a);
}
";

struct Gpu {
    rs: egui_wgpu::RenderState,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// Across and down, each pass its parameters.
    params: [wgpu::Buffer; 2],
    /// Where a picture is drawn and blurred across, shared by the pictures of
    /// a frame: each is rendered and blurred in a submission of its own.
    work: Option<Work>,
    /// The blurred pictures, one per picture of the frame, kept until it is
    /// painted.
    outs: Vec<Out>,
    frame: u64,
    used: usize,
    capture: Option<Capture>,
    /// The texture of the first capture of a frame, kept from frame to
    /// frame: while what is under the surfaces stays the same — a panel
    /// opening over a still canvas — it is not drawn and blurred again.
    kept: Option<Out>,
    /// The frame, the surfaces' reach on it, and on the one before.
    wanted: (u64, Vec<Rect>, Vec<Rect>),
}

struct Work {
    size: [u32; 2],
    drawn: wgpu::TextureView,
    /// Drawn, then across: what each pass reads.
    reads: [wgpu::BindGroup; 2],
    across: wgpu::TextureView,
}

struct Out {
    size: [u32; 2],
    view: wgpu::TextureView,
    id: egui::TextureId,
}

/// Readies the blur on the window's GPU; without one, pictures stay sharp.
pub fn install(rs: Option<&egui_wgpu::RenderState>) {
    let Some(rs) = rs else { return };
    let d = &rs.device;
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blur"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
    let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("blur"),
        entries: &[
            entry(0, wgpu::BindingType::Texture { multisampled: false, sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2 }),
            entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
        ],
    });
    let pipeline_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blur"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("blur"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    let param = || d.create_buffer(&wgpu::BufferDescriptor { label: Some("blur"), size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let params = [param(), param()];
    let _ = GPU.set(Mutex::new(Gpu { rs: rs.clone(), pipeline, layout, params, work: None, outs: Vec::new(), frame: u64::MAX, used: 0, capture: None, kept: None, wanted: (u64::MAX, Vec::new(), Vec::new()) }));
}

pub fn ready() -> bool {
    GPU.get().is_some()
}

/// `shapes` as one picture blurred by `sigma` points and painted at
/// `opacity`, cut to `clip`; None when none of it shows.
pub fn picture(ctx: &egui::Context, shapes: Vec<ClippedShape>, sigma: f32, opacity: f32, clip: Rect) -> Option<ClippedShape> {
    let seen = shapes.iter().map(|c| (c.transform_after_tessellation * c.shape.visual_bounding_rect()).intersect(c.clip_rect)).fold(Rect::NOTHING, |a, r| if r.is_positive() { a.union(r) } else { a });
    // As fine as the blur needs: two pixels of deviation at most, the
    // picture laid back stretched, which the blur hides.
    let scale = (2.0 / (sigma * ctx.pixels_per_point())).clamp(DOWN, 1.0);
    let (id, at, uv) = render(ctx, shapes, seen.expand(sigma * 3.0).intersect(clip), sigma, 1.0, false, scale, false)?;
    let mut mesh = Mesh::with_texture(id);
    mesh.add_rect_with_uv(at, uv, Color32::WHITE.gamma_multiply(opacity));
    Some(ClippedShape::new(clip, Shape::mesh(mesh)))
}

/// The grid what the surfaces want taken is laid on, in points.
const GRID: f32 = 128.0;

/// Backdrops are drawn at a quarter of the resolution: under a blur of
/// 20 points, finer detail would not show.
const DOWN: f32 = 0.25;

/// What the frame holds under the floating surfaces of a layer, taken at
/// the first of them and blurred once for all, as a compositor does: taken
/// again for another layer (a list on its own over a panel), or for a
/// surface outside it. Surfaces of one layer over one another show what is
/// under the lowest.
#[derive(Clone)]
struct Capture {
    frame: u64,
    layer: egui::LayerId,
    /// What it covers: the surfaces' reach on the frame before, each apart
    /// (one box for the top bar and the dock would be the whole canvas).
    region: Vec<Rect>,
    /// What was drawn, over what, and whether into `Gpu::kept`.
    shapes: Vec<ClippedShape>,
    bounds: Rect,
    kept: bool,
    id: egui::TextureId,
    at: Rect,
    uv: Rect,
}

/// What shows under `rect` of `layer` at this point of the frame — the
/// layers composited under it, and what it holds so far — blurred by
/// `sigma` points and saturated by `saturate`, as a fill for `rect` at
/// `radius`; None when there is no GPU to blur it. Text and what is smaller
/// than the blur are left out of it: blurred this much, they would be a
/// faint tint, and they are most of what tessellating a canvas again costs.
pub fn backdrop(ctx: &egui::Context, layer: egui::LayerId, rect: Rect, radius: f32, sigma: f32, saturate: f32) -> Option<Shape> {
    let gpu = GPU.get()?;
    let frame = ctx.cumulative_frame_nr();
    // In the window's space: a layer's transform comes at the end.
    let global = ctx.layer_transform_to_global(layer).map_or(rect, |t| t * rect);
    let reach = global.expand(sigma * 3.0).intersect(ctx.content_rect());
    // Wanted on a grid, so that what is taken changes as little as the
    // surfaces move — the same, it is not drawn again.
    let grid = |v: f32, up: bool| if up { (v / GRID).ceil() * GRID } else { (v / GRID).floor() * GRID };
    let wanted = Rect::from_min_max(pos2(grid(reach.left(), false), grid(reach.top(), false)), pos2(grid(reach.right(), true), grid(reach.bottom(), true))).intersect(ctx.content_rect());
    // The sheets over the scrim (palette, settings, lists) paint their own
    // ground, opaque, and a capture of their own would be paid for nothing;
    // the box they grow from an island in shows what is under the island,
    // the frame's capture, so that the island it folds back into matches it.
    // Growing, the box went past what was taken on the frames it crossed a
    // line of the grid, and lost its glass on those alone: a blink. While a
    // sheet asks, the next frames take the whole window, a quarter of it.
    let sheet = layer.order >= egui::Order::Foreground;
    let wanted = if sheet { ctx.content_rect() } else { wanted };
    let (last, region) = {
        let mut g = gpu.lock().unwrap_or_else(|e| e.into_inner());
        // In use this frame, drawn again or not: `idle` keeps its textures.
        g.touch(frame);
        if g.wanted.0 != frame {
            let before = std::mem::take(&mut g.wanted.1);
            g.wanted = (frame, Vec::new(), before);
        }
        if !g.wanted.1.iter().any(|r| r.contains_rect(wanted)) {
            g.wanted.1.push(wanted);
        }
        let last = g.capture.clone().filter(|c| c.frame == frame && (c.layer == layer || sheet) && c.region.iter().any(|r| r.contains_rect(reach)));
        (last, g.wanted.1.iter().chain(&g.wanted.2).copied().collect::<Vec<_>>())
    };
    let c = match last {
        Some(c) => c,
        None if sheet => return None,
        None => {
            // Composited order by order, each in last frame's order (`drain`).
            // The layers under it, and itself so far.
            let mut order: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().filter(|l| l.order <= layer.order).collect());
            if !order.contains(&layer) {
                order.push(layer);
            }
            order.sort_by_key(|l| l.order);
            order.truncate(order.iter().position(|&l| l == layer).unwrap_or(order.len()) + 1);
            // Read ahead: the context is locked while the shapes are.
            let moved: Vec<Option<TSTransform>> = order.iter().map(|&id| ctx.layer_transform_to_global(id)).collect();
            // Under the blur, what is smaller than its deviation is a tint.
            let small = sigma;
            let shapes = ctx.graphics(|g| {
                let mut shapes = Vec::new();
                for (&id, &t) in order.iter().zip(&moved) {
                    for c in g.get(id).into_iter().flat_map(|list| list.all_entries()) {
                        let seen = (c.transform_after_tessellation * c.shape.visual_bounding_rect()).intersect(c.clip_rect);
                        if !matches!(c.shape, Shape::Text(_)) && seen.width().max(seen.height()) >= small && region.iter().any(|r| t.map_or(seen, |t| t * seen).intersects(*r)) {
                            let mut c = c.clone();
                            if let Some(t) = t {
                                c.transform(t);
                            }
                            shapes.push(c);
                        }
                    }
                }
                shapes
            });
            let bounds = region.iter().fold(Rect::NOTHING, |a, r| a.union(*r));
            let before = gpu.lock().unwrap_or_else(|e| e.into_inner()).capture.take();
            // The first of the frame goes into the kept texture; another
            // would overwrite what surfaces already painted show.
            let keep = before.as_ref().is_none_or(|b| b.frame != frame);
            let c = match before.filter(|b| keep && b.kept && b.layer == layer && b.bounds == bounds && b.shapes == shapes) {
                Some(same) => Capture { frame, region, ..same },
                None => {
                    let (id, at, uv) = render(ctx, shapes.clone(), bounds, sigma, saturate, true, DOWN, keep)?;
                    Capture { frame, layer, region, shapes, bounds, kept: keep, id, at, uv }
                }
            };
            gpu.lock().unwrap_or_else(|e| e.into_inner()).capture = Some(c.clone());
            c
        }
    };
    // The part of the picture under `rect`.
    let k = vec2(c.uv.width() / c.at.width(), c.uv.height() / c.at.height());
    let under = Rect::from_min_max(c.uv.min + (global.min - c.at.min) * k, c.uv.min + (global.max - c.at.min) * k);
    Some(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(c.id, under).into())
}

/// `shapes` drawn over `bounds` at `scale` of the resolution, blurred and
/// saturated: the texture, where
/// it goes, and the part of the texture that holds it. Past its edges the
/// picture is nothing, or for a backdrop (`clamp`) its edge stretched, the
/// screen going on beyond the window.
#[allow(clippy::too_many_arguments)]
fn render(ctx: &egui::Context, mut shapes: Vec<ClippedShape>, bounds: Rect, sigma: f32, saturate: f32, clamp: bool, scale: f32, keep: bool) -> Option<(egui::TextureId, Rect, Rect)> {
    let mut gpu = GPU.get()?.lock().unwrap_or_else(|e| e.into_inner());
    let bounds = bounds.intersect(ctx.content_rect());
    if !bounds.is_positive() || shapes.is_empty() {
        return None;
    }
    let ppp = ctx.pixels_per_point() * scale;
    let (x0, y0) = ((bounds.min.x * ppp).floor(), (bounds.min.y * ppp).floor());
    let size = [((bounds.max.x * ppp).ceil() - x0) as u32, ((bounds.max.y * ppp).ceil() - y0) as u32];
    // Drawn from the picture's corner, on whole pixels.
    let origin = pos2(x0, y0) / ppp;
    let to = TSTransform::from_translation(-origin.to_vec2());
    for c in &mut shapes {
        c.transform(to);
    }
    let prims = ctx.tessellate(shapes, ppp);

    gpu.touch(ctx.cumulative_frame_nr());
    gpu.fit(size);
    if keep {
        gpu.keep(size);
    } else {
        let slot = gpu.used;
        gpu.used += 1;
        gpu.out(slot, size);
    }
    let g = &*gpu;
    let out = if keep { g.kept.as_ref()? } else { &g.outs[g.used - 1] };
    let work = g.work.as_ref()?;
    let (d, q) = (&g.rs.device, &g.rs.queue);
    let mut renderer = g.rs.renderer.write();
    let mut enc = d.create_command_encoder(&Default::default());
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: ppp };
    let mut cmds = renderer.update_buffers(d, q, &mut enc, &prims, &screen);
    {
        let mut pass = begin(&mut enc, &work.drawn).forget_lifetime();
        renderer.render(&mut pass, &prims, &screen);
    }
    for (i, (dir, target, sat)) in [([1, 0], &work.across, 1.0), ([0, 1], &out.view, saturate)].into_iter().enumerate() {
        let mut bytes = Vec::with_capacity(32);
        for v in [dir[0], dir[1], size[0] as i32, size[1] as i32] {
            bytes.extend_from_slice(&v.to_ne_bytes());
        }
        bytes.extend_from_slice(&[sigma * ppp, sat].map(f32::to_ne_bytes).concat());
        bytes.extend_from_slice(&[u32::from(clamp), 0].map(u32::to_ne_bytes).concat());
        q.write_buffer(&g.params[i], 0, &bytes);
        let mut pass = begin(&mut enc, target);
        pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, size[0], size[1]);
        pass.set_pipeline(&g.pipeline);
        pass.set_bind_group(0, &work.reads[i], &[]);
        pass.draw(0..3, 0..1);
    }
    cmds.push(enc.finish());
    q.submit(cmds);

    let full = out.size;
    let at = Rect::from_min_size(origin, vec2(size[0] as f32, size[1] as f32) / ppp);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(size[0] as f32 / full[0] as f32, size[1] as f32 / full[1] as f32));
    Some((out.id, at, uv))
}

/// Lets the textures go once a frame has passed without a blur.
pub fn idle(ctx: &egui::Context) {
    let Some(gpu) = GPU.get() else { return };
    let mut gpu = gpu.lock().unwrap_or_else(|e| e.into_inner());
    if gpu.frame == ctx.cumulative_frame_nr() || (gpu.work.is_none() && gpu.outs.is_empty() && gpu.kept.is_none()) {
        return;
    }
    let outs: Vec<Out> = std::mem::take(&mut gpu.outs).into_iter().chain(gpu.kept.take()).collect();
    let mut renderer = gpu.rs.renderer.write();
    for o in &outs {
        renderer.free_texture(&o.id);
    }
    drop(renderer);
    gpu.work = None;
    gpu.capture = None;
}

/// A pass over `view`, cleared to nothing.
fn begin<'a>(enc: &'a mut wgpu::CommandEncoder, view: &'a wgpu::TextureView) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("blur"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
        ..Default::default()
    })
}

/// Grown in steps, so that a box that changes size every frame does not
/// make new textures every frame.
fn grown(have: [u32; 2], need: [u32; 2]) -> Option<[u32; 2]> {
    (need[0] > have[0] || need[1] > have[1]).then(|| [have[0].max(need[0].next_multiple_of(256)), have[1].max(need[1].next_multiple_of(256))])
}

impl Gpu {
    /// The frame's textures start again from the first.
    fn touch(&mut self, frame: u64) {
        if self.frame != frame {
            (self.frame, self.used) = (frame, 0);
        }
    }

    fn texture(&self, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
        let read = format.remove_srgb_suffix();
        self.rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("blur"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: if read == format { &[] } else { std::slice::from_ref(&read) },
        })
    }

    fn fit(&mut self, need: [u32; 2]) {
        let have = self.work.as_ref().map_or([0, 0], |w| w.size);
        let Some(size) = grown(have, need) else { return };
        // egui draws into the framebuffer's format; the pass reads it as
        // stored, in gamma space.
        let format = self.rs.target_format;
        let drawn = self.texture(size, format);
        let read = drawn.create_view(&wgpu::TextureViewDescriptor { format: Some(format.remove_srgb_suffix()), ..Default::default() });
        let across = self.texture(size, wgpu::TextureFormat::Rgba8Unorm).create_view(&Default::default());
        let group = |view: &wgpu::TextureView, params: &wgpu::Buffer| {
            self.rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blur"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: params.as_entire_binding() }],
            })
        };
        let reads = [group(&read, &self.params[0]), group(&across, &self.params[1])];
        self.work = Some(Work { size, drawn: drawn.create_view(&Default::default()), reads, across });
    }

    /// The kept texture, at least `need` large.
    fn keep(&mut self, need: [u32; 2]) {
        let have = self.kept.as_ref().map_or([0, 0], |o| o.size);
        let Some(size) = grown(have, need) else { return };
        let view = self.texture(size, wgpu::TextureFormat::Rgba8Unorm).create_view(&Default::default());
        let mut renderer = self.rs.renderer.write();
        let id = match &self.kept {
            Some(o) => {
                renderer.update_egui_texture_from_wgpu_texture(&self.rs.device, &view, wgpu::FilterMode::Linear, o.id);
                o.id
            }
            None => renderer.register_native_texture(&self.rs.device, &view, wgpu::FilterMode::Linear),
        };
        self.kept = Some(Out { size, view, id });
    }

    /// The picture's texture in `slot`, at least `need` large.
    fn out(&mut self, slot: usize, need: [u32; 2]) -> usize {
        let have = self.outs.get(slot).map_or([0, 0], |o| o.size);
        if let Some(size) = grown(have, need) {
            let view = self.texture(size, wgpu::TextureFormat::Rgba8Unorm).create_view(&Default::default());
            let mut renderer = self.rs.renderer.write();
            if let Some(o) = self.outs.get_mut(slot) {
                renderer.update_egui_texture_from_wgpu_texture(&self.rs.device, &view, wgpu::FilterMode::Linear, o.id);
                (o.size, o.view) = (size, view);
            } else {
                let id = renderer.register_native_texture(&self.rs.device, &view, wgpu::FilterMode::Linear);
                self.outs.push(Out { size, view, id });
            }
        }
        slot
    }
}
