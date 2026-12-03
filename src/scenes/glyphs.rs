//! Neon Glyphs: a tilted slab of scrambling neon characters, ray-marched per pixel through a 3D
//! grid of cells (glyphs from a bundled-font atlas), blended over last frame for short trails
//! (ping-ponged between two textures), then composited with an edge fade and colour fringe.
//! Beats send burst rings across the slab; the drift and scramble clocks are integrated here.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

use super::{Params, Scene, SceneConfig, SceneFrame, SceneSettings};
use crate::gpu::{self, make_tex, GpuCtx, Tex, HDR_FORMAT};
use crate::ui::widgets::{knob, num, PCT};
use crate::ui::Tokens;
use crate::vis::VisState;

/// The characters that scramble through the cells.
const CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#$%&*+=<>?!";
/// Atlas cell size in pixels; the shader's LOD maths assumes 64.
const ATLAS_CELL: u32 = 64;
const ATLAS_COLUMNS: u32 = 16;
/// Burst rings alive at once. Must match the `burst` array in glyphs.wgsl.
const MAX_BURSTS: usize = 4;
/// How long a burst ring lasts. Must match `BURST_SECONDS` in glyphs.wgsl.
const BURST_SECONDS: f32 = 1.6;
/// Trails, kept at full colour between frames.
const TRAIL_FORMAT: wgpu::TextureFormat = HDR_FORMAT;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Cell size in pixels at 1080p.
    pub cell: f32,
    /// Thickness of the slab, in cells.
    pub depth: f32,
    /// Lean back, in degrees.
    pub tilt: f32,
    /// Turn sideways, in degrees.
    pub turn: f32,
    /// Vertical field of view, in degrees.
    pub fov: f32,
    pub sway: f32,
    pub density: f32,
    pub speed: f32,
    pub scramble: f32,
    pub flicker: f32,
    pub trails: f32,
    pub fade: f32,
    pub fringe: f32,
    /// Replaces the app-wide film grain while this scene is on screen.
    pub film_grain: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cell: 26.0,
            depth: 12.0,
            tilt: 25.0,
            turn: 0.0,
            fov: 60.0,
            sway: 0.5,
            density: 0.1,
            speed: 1.0,
            scramble: 0.5,
            flicker: 0.5,
            trails: 0.25,
            fade: 0.75,
            fringe: 0.5,
            film_grain: super::FILM_GRAIN_MAX,
        }
    }
}

impl SceneConfig for Settings {
    fn ui(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        let d = Self::default();
        knob(ui, t, "Cell size", &mut self.cell, d.cell, 8.0..=48.0, num(0, " px"));
        knob(ui, t, "Depth", &mut self.depth, d.depth, 1.0..=32.0, num(0, " cells"));
        knob(ui, t, "Tilt", &mut self.tilt, d.tilt, -80.0..=80.0, num(0, "°"));
        knob(ui, t, "Turn", &mut self.turn, d.turn, -80.0..=80.0, num(0, "°"));
        knob(ui, t, "Field of view", &mut self.fov, d.fov, 10.0..=120.0, num(0, "°"));
        knob(ui, t, "Sway", &mut self.sway, d.sway, 0.0..=2.0, num(2, ""));
        knob(ui, t, "Density", &mut self.density, d.density, 0.0..=1.0, PCT);
        knob(ui, t, "Speed", &mut self.speed, d.speed, 0.0..=4.0, num(2, "×"));
        knob(ui, t, "Scramble", &mut self.scramble, d.scramble, 0.0..=4.0, num(2, ""));
        knob(ui, t, "Flicker", &mut self.flicker, d.flicker, 0.0..=1.0, PCT);
        knob(ui, t, "Trails", &mut self.trails, d.trails, 0.0..=1.0, PCT);
        knob(ui, t, "Edge fade", &mut self.fade, d.fade, 0.0..=1.0, PCT);
        knob(ui, t, "Colour fringe", &mut self.fringe, d.fringe, 0.0..=2.0, num(2, ""));
    }

    fn randomize(&mut self, r: &mut dyn FnMut(f32, f32) -> f32) {
        self.cell = r(18.0, 36.0).round();
        self.depth = r(6.0, 20.0).round();
        self.tilt = r(5.0, 50.0).round() * if r(0.0, 1.0) < 0.8 { 1.0 } else { -1.0 };
        self.turn = r(-25.0, 25.0).round();
        self.fov = r(40.0, 90.0).round();
        self.sway = r(0.2, 1.2);
        self.density = r(0.06, 0.25);
        self.speed = r(0.6, 2.0);
        self.scramble = r(0.2, 1.5);
        self.flicker = r(0.2, 0.8);
        self.trails = r(0.0, 0.6);
        self.fade = r(0.4, 0.9);
        self.fringe = r(0.0, 1.0);
        self.film_grain = r(0.6, super::FILM_GRAIN_MAX);
    }
}

/// Must match `Params` in glyphs.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlyphParams {
    cell: f32,
    focal: f32,
    depth: f32,
    time: f32,
    glyph_time: f32,
    density: f32,
    flicker: f32,
    /// Half the slab's visible width, in cells (spreads the spectrum across it).
    span: f32,
    count: f32,
    cols: f32,
    rows: f32,
    bursts: f32,
    /// How much of this frame replaces the trails.
    blend: f32,
    fade: f32,
    aberration: f32,
    power: f32,
    u: [f32; 4],
    v: [f32; 4],
    n: [f32; 4],
    burst: [[f32; 4]; MAX_BURSTS],
    /// 16 bands, each the mean of four of the 64.
    bands: [[f32; 4]; 4],
}

/// A burst ring: where on the slab (in cells) and when it started (scene clock).
#[derive(Clone, Copy)]
struct Burst {
    x: f32,
    y: f32,
    start: f32,
}

pub struct NeonGlyphs {
    pipe: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    /// Owns the texture behind the atlas binding in `bg`.
    _atlas: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    trail: [Tex; 2],
    /// Atlas plus `trail[i]`, for each `i`.
    bg: [wgpu::BindGroup; 2],
    /// Which `trail` texture holds the newest frame.
    idx: usize,
    aspect: f32,
    /// Seconds on screen, unscaled (sway, burst ages).
    clock: f32,
    /// Drift clock, sped up by the music.
    time: f32,
    /// Scramble clock, sped up by hats.
    glyph_time: f32,
    last_beats: u32,
    bursts: Vec<Burst>,
    rng: u32,
}

impl NeonGlyphs {
    pub fn new(gpu: &GpuCtx, size: (u32, u32)) -> Self {
        let m = gpu.module("glyphs", include_str!("../shaders/glyphs.wgsl"));
        let layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glyphs"),
            bind_group_layouts: &[&gpu.layouts.g0, &gpu.layouts.tex2],
            push_constant_ranges: &[],
        });
        let atlas = build_atlas(gpu.device, gpu.queue);
        let atlas_view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let trail = trails(gpu, size);
        let bg = [bind(gpu, &atlas_view, &trail[0].view), bind(gpu, &atlas_view, &trail[1].view)];
        Self {
            pipe: gpu.fullscreen(&layout, &m, "fs_glyphs", TRAIL_FORMAT, None),
            composite: gpu.fullscreen(&layout, &m, "fs_glyphs_out", HDR_FORMAT, None),
            _atlas: atlas,
            atlas_view,
            trail,
            bg,
            idx: 0,
            aspect: size.0 as f32 / size.1.max(1) as f32,
            clock: 0.0,
            time: 0.0,
            glyph_time: 0.0,
            last_beats: 0,
            bursts: Vec::with_capacity(MAX_BURSTS + 1),
            rng: 0x9e37_79b9,
        }
    }

    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn trails(gpu: &GpuCtx, (w, h): (u32, u32)) -> [Tex; 2] {
    [make_tex(gpu.device, w, h, TRAIL_FORMAT, "glyph trail"), make_tex(gpu.device, w, h, TRAIL_FORMAT, "glyph trail")]
}

fn bind(gpu: &GpuCtx, atlas: &wgpu::TextureView, trail: &wgpu::TextureView) -> wgpu::BindGroup {
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("glyphs"),
        layout: &gpu.layouts.tex2,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(atlas) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(trail) },
        ],
    })
}

/// The slab's axes for a lean back of `tilt` and a turn of `turn` degrees: U and V across it,
/// N through it.
fn basis(tilt: f32, turn: f32) -> [[f32; 3]; 3] {
    let (sa, ca) = tilt.to_radians().sin_cos();
    let (sb, cb) = turn.to_radians().sin_cos();
    let apply = |v: [f32; 3]| {
        let p = [v[0], v[1] * ca + v[2] * sa, -v[1] * sa + v[2] * ca];
        [p[0] * cb + p[2] * sb, p[1], -p[0] * sb + p[2] * cb]
    };
    [apply([1.0, 0.0, 0.0]), apply([0.0, 1.0, 0.0]), apply([0.0, 0.0, 1.0])]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Where the screen point (`x`, `y`, both 0..1 from the top left) lands on the slab's middle
/// plane, in cells, or `None` if that ray misses it.
fn project(x: f32, y: f32, aspect: f32, focal: f32, cell: f32, [u, v, n]: [[f32; 3]; 3]) -> Option<(f32, f32)> {
    let d = [(x - 0.5) * aspect, 0.5 - y, -focal];
    let dn = dot(d, n);
    if dn > -1e-5 {
        return None;
    }
    let t = -focal * n[2] / dn;
    let p = [d[0] * t, d[1] * t, d[2] * t + focal];
    Some((dot(p, u) / cell, dot(p, v) / cell))
}

impl Scene for NeonGlyphs {
    fn resize(&mut self, gpu: &GpuCtx, size: (u32, u32)) {
        self.trail = trails(gpu, size);
        self.bg = [bind(gpu, &self.atlas_view, &self.trail[0].view), bind(gpu, &self.atlas_view, &self.trail[1].view)];
        self.aspect = size.0 as f32 / size.1.max(1) as f32;
    }

    fn params(&mut self, vis: &VisState, settings: &SceneSettings, p: &mut Params) {
        let s = &settings.glyphs;
        let dt = vis.dt;
        self.clock += dt;
        // Drift gently when it's quiet and hurry along with the music.
        self.time += dt * 0.15 * s.speed * (1.0 + vis.energy * 1.5 + vis.kick * 1.5);
        self.glyph_time += dt * s.scramble * (1.0 + vis.hat * 3.0 + vis.treble * 1.5);

        let tilt = s.tilt + s.sway * 4.0 * (self.clock * 0.17 + 1.1).sin();
        let turn = s.turn + s.sway * 9.0 * (self.clock * 0.11).sin();
        let b = basis(tilt, turn);
        let focal = 1.0 / (s.fov.to_radians() / 2.0).tan();
        let cell = s.cell / 1080.0;

        // Each beat starts a burst ring somewhere toward the middle of the screen.
        let beats = vis.beats();
        if beats != self.last_beats {
            self.last_beats = beats;
            let (x, y) = (0.2 + 0.6 * self.random(), 0.25 + 0.5 * self.random());
            if let Some((x, y)) = project(x, y, self.aspect, focal, cell, b) {
                self.bursts.push(Burst { x, y, start: self.clock });
                if self.bursts.len() > MAX_BURSTS {
                    self.bursts.remove(0);
                }
            }
        }
        let clock = self.clock;
        self.bursts.retain(|k| clock - k.start < BURST_SECONDS);
        let mut burst = [[0.0; 4]; MAX_BURSTS];
        for (slot, k) in burst.iter_mut().zip(&self.bursts) {
            *slot = [k.x, k.y, clock - k.start, 1.0];
        }

        let tau = s.trails * 0.15;
        let blend = if tau <= 0.001 { 1.0 } else { 1.0 - (-dt.max(1.0 / 240.0) / tau).exp() };
        let mut bands = [[0.0; 4]; 4];
        for (i, q) in vis.bands.as_chunks::<4>().0.iter().enumerate() {
            bands[i / 4][i % 4] = q.iter().sum::<f32>() / 4.0;
        }
        let rows = (CHARS.len() as u32).div_ceil(ATLAS_COLUMNS);
        p.set(&GlyphParams {
            cell,
            focal,
            depth: s.depth.round(),
            time: self.time,
            glyph_time: self.glyph_time,
            density: s.density,
            flicker: s.flicker * 0.07 * (1.0 + vis.hat * 2.0),
            span: (0.5 * self.aspect / cell).max(1.0),
            count: CHARS.len() as f32,
            cols: ATLAS_COLUMNS as f32,
            rows: rows as f32,
            bursts: self.bursts.len() as f32,
            blend,
            fade: s.fade,
            aberration: s.fringe,
            power: 0.9 * (0.8 + vis.energy * 0.5 + vis.kick * 0.4),
            u: [b[0][0], b[0][1], b[0][2], 0.0],
            v: [b[1][0], b[1][1], b[1][2], 0.0],
            n: [b[2][0], b[2][1], b[2][2], 0.0],
            burst,
            bands,
        });
    }

    fn encode(&mut self, enc: &mut wgpu::CommandEncoder, f: &SceneFrame) {
        self.idx ^= 1;
        let (cur, prev) = (self.idx, self.idx ^ 1);
        let black = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        // Right after switching here the old trails are stale: start from black.
        if f.fresh {
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("glyph trail clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.trail[prev].view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: black, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }
        gpu::fullscreen_pass(enc, &self.trail[cur].view, black, &self.pipe, f.g0, Some(&self.bg[prev]));
        gpu::fullscreen_pass(enc, f.target, black, &self.composite, f.g0, Some(&self.bg[cur]));
    }
}

/// Rasterize `CHARS` (Hack, from egui's bundled fonts) into a grid of 64 px cells, coverage in
/// R, with a full mip chain so distant glyphs stay smooth.
fn build_atlas(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

    let chars: Vec<char> = CHARS.chars().collect();
    let rows = (chars.len() as u32).div_ceil(ATLAS_COLUMNS);
    let (w, h) = (ATLAS_CELL * ATLAS_COLUMNS, ATLAS_CELL * rows);
    let mut px = vec![0u8; (w * h) as usize];
    let font = FontRef::try_from_slice(epaint_default_fonts::HACK_REGULAR).expect("bundled font");
    let sf = font.as_scaled(PxScale::from(ATLAS_CELL as f32 * 0.74));
    for (i, &ch) in chars.iter().enumerate() {
        let (col, row) = (i as u32 % ATLAS_COLUMNS, i as u32 / ATLAS_COLUMNS);
        let id = font.glyph_id(ch);
        let x0 = (col * ATLAS_CELL) as f32 + (ATLAS_CELL as f32 - sf.h_advance(id)) / 2.0;
        // Centre the em box vertically, like canvas `textBaseline = middle`.
        let baseline = (row * ATLAS_CELL) as f32 + ATLAS_CELL as f32 / 2.0 + (sf.ascent() + sf.descent()) / 2.0 + 2.0;
        let glyph = id.with_scale_and_position(sf.scale(), ab_glyph::point(x0, baseline));
        if let Some(outline) = font.outline_glyph(glyph) {
            let b = outline.px_bounds();
            outline.draw(|gx, gy, c| {
                let (x, y) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if x >= 0 && y >= 0 && (x as u32) < w && (y as u32) < h {
                    let p = &mut px[(y as u32 * w + x as u32) as usize];
                    *p = (*p).max((c.clamp(0.0, 1.0) * 255.0) as u8);
                }
            });
        }
    }

    let mips = 32 - w.max(h).leading_zeros();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glyph atlas"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let base = image::GrayImage::from_raw(w, h, px).expect("atlas size");
    for level in 0..mips {
        let (lw, lh) = ((w >> level).max(1), (h >> level).max(1));
        let img = if level == 0 { base.clone() } else { image::imageops::resize(&base, lw, lh, image::imageops::FilterType::Triangle) };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            img.as_raw(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw), rows_per_image: None },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
    }
    tex
}
