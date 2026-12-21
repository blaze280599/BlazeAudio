//! Particle Rays: a full-screen pass draws light shafts fanning down from the top edge, then
//! thousands of motes drifting in them are added on top as instanced quads, placed entirely in the
//! vertex shader. After the React Bits component, with beats and highs in place of the cursor.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

use super::{Params, Scene, SceneConfig, SceneFrame, SceneSettings};
use crate::gpu::{self, GpuCtx, HDR_FORMAT};
use crate::palette::{linear_to_srgb, Rgb};
use crate::ui::widgets::{choice, knob, num, PCT};
use crate::ui::Tokens;
use crate::vis::VisState;

/// Ripples alive at once. Must match the `waves` array in rays.wgsl.
const MAX_WAVES: usize = 6;
/// By this age a ripple has left the screen and its motes have settled.
const WAVE_SECONDS: f32 = 2.2;
const INTRO_SECONDS: f32 = 1.6;
/// How far into the intro its own ripple goes off.
const INTRO_RIPPLE: f32 = 0.46;
const MAX_PARTICLES: u32 = 60_000;
/// The component's own ray and particle colours (sRGB).
const EMBER: [[u8; 3]; 2] = [[0xff, 0x4d, 0x3d], [0xff, 0x92, 0x70]];

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Colors {
    /// Rays in the album's primary colour, particles in its secondary.
    Album,
    /// The fixed red and peach of the effect this follows.
    Ember,
}

/// Where beats send their ripples from.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Ripples {
    Source,
    /// A different spot in the beam each time.
    Scattered,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub colors: Colors,
    pub brightness: f32,
    pub spread: f32,
    pub length: f32,
    /// Where the source sits along the top edge, 0 (left) to 1 (right).
    pub origin: f32,
    /// Degrees from straight down; positive leans right.
    pub angle: f32,
    pub rays: u32,
    /// How much the spectrum shapes the rays.
    pub spectrum: f32,
    pub particles: u32,
    pub particle_size: f32,
    pub speed: f32,
    pub sparkle: f32,
    /// Radius of the sparkling patch, as a fraction of the shorter side.
    pub sparkle_size: f32,
    pub ripples: Ripples,
    pub ripple: f32,
    pub ripple_speed: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            colors: Colors::Album,
            brightness: 1.0,
            spread: 1.0,
            length: 1.0,
            origin: 0.5,
            angle: 0.0,
            rays: 12,
            spectrum: 0.6,
            particles: 16_500,
            particle_size: 1.0,
            speed: 1.0,
            sparkle: 1.0,
            sparkle_size: 0.16,
            ripples: Ripples::Source,
            ripple: 1.0,
            ripple_speed: 1.0,
        }
    }
}

impl SceneConfig for Settings {
    fn ui(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        let d = Self::default();
        choice(ui, t, "Colours", &mut self.colors, d.colors, &[(Colors::Album, "Album"), (Colors::Ember, "Ember")]);
        knob(ui, t, "Brightness", &mut self.brightness, d.brightness, 0.2..=2.0, PCT);
        knob(ui, t, "Spread", &mut self.spread, d.spread, 0.3..=3.0, num(2, "×").log());
        knob(ui, t, "Length", &mut self.length, d.length, 0.4..=2.0, num(2, "×"));
        knob(ui, t, "Position", &mut self.origin, d.origin, 0.0..=1.0, PCT);
        knob(ui, t, "Angle", &mut self.angle, d.angle, -75.0..=75.0, num(0, "°"));
        knob(ui, t, "Rays", &mut self.rays, d.rays, 1..=40, num(0, ""));
        knob(ui, t, "Spectrum", &mut self.spectrum, d.spectrum, 0.0..=1.0, PCT);
        knob(ui, t, "Particles", &mut self.particles, d.particles, 0..=MAX_PARTICLES, num(0, ""));
        knob(ui, t, "Particle size", &mut self.particle_size, d.particle_size, 0.3..=4.0, num(2, "×").log());
        knob(ui, t, "Speed", &mut self.speed, d.speed, 0.0..=4.0, num(2, "×"));
        knob(ui, t, "Sparkle", &mut self.sparkle, d.sparkle, 0.0..=2.0, PCT);
        knob(ui, t, "Sparkle size", &mut self.sparkle_size, d.sparkle_size, 0.05..=0.6, PCT);
        choice(ui, t, "Ripples from", &mut self.ripples, d.ripples, &[(Ripples::Source, "Source"), (Ripples::Scattered, "Scattered")]);
        knob(ui, t, "Ripples", &mut self.ripple, d.ripple, 0.0..=2.0, PCT);
        knob(ui, t, "Ripple speed", &mut self.ripple_speed, d.ripple_speed, 0.3..=3.0, num(2, "×"));
    }

    fn randomize(&mut self, r: &mut dyn FnMut(f32, f32) -> f32) {
        self.brightness = r(0.85, 1.25);
        self.spread = 0.7 * 2.5f32.powf(r(0.0, 1.0));
        self.length = r(0.85, 1.4);
        // Mostly straight down from the middle; otherwise from one side, leaning across.
        (self.origin, self.angle) = if r(0.0, 1.0) < 0.6 {
            (0.5, 0.0)
        } else {
            let o = r(0.15, 0.85);
            (o, ((0.5 - o) * r(40.0, 90.0)).round())
        };
        self.rays = r(6.0, 24.99) as u32;
        self.spectrum = r(0.3, 1.0);
        self.particles = r(10_000.0, 30_000.0) as u32;
        self.particle_size = r(0.8, 1.6);
        self.speed = r(0.6, 2.0);
        self.sparkle = r(0.5, 1.5);
        self.sparkle_size = r(0.12, 0.3);
        self.ripples = if r(0.0, 1.0) < 0.6 { Ripples::Source } else { Ripples::Scattered };
        self.ripple = r(0.5, 1.4);
        self.ripple_speed = r(0.7, 1.4);
    }
}

/// Must match `Params` in rays.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RaysParams {
    source: [f32; 2],
    scale: [f32; 2],
    turn: [f32; 2],
    time: f32,
    clock: f32,
    reveal: f32,
    rays: f32,
    light: f32,
    wave_count: f32,
    size: f32,
    spectrum: f32,
    _pad: [f32; 2],
    spot: [f32; 4],
    tint: [f32; 4],
    dust: [f32; 4],
    /// Origin, age and strength.
    waves: [[f32; 4]; MAX_WAVES],
}

pub struct ParticleRays {
    beam: wgpu::RenderPipeline,
    motes: wgpu::RenderPipeline,
    aspect: f32,
    particles: u32,
    /// Drift clock, hurried by the music. f64 so it stays smooth after hours on screen.
    time: f64,
    /// Real seconds, for the sparkle's flicker and wander.
    clock: f64,
    reveal: f32,
    /// Sparkle strength, eased.
    sparkle: f32,
    last_beats: Option<u32>,
    /// Oldest first, laid out like `RaysParams::waves`.
    waves: Vec<[f32; 4]>,
}

impl ParticleRays {
    pub fn new(gpu: &GpuCtx, size: (u32, u32)) -> Self {
        let m = gpu.module("rays", include_str!("../shaders/rays.wgsl"));
        let layout = gpu.layout(false);
        let beam = gpu.fullscreen(&layout, &m, "fs_rays", HDR_FORMAT, None);
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let motes = gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vs_mote"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &m, entry_point: Some("vs_mote"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &m,
                entry_point: Some("fs_mote"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState { color: add, alpha: add }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
            cache: None,
        });
        Self {
            beam,
            motes,
            aspect: size.0 as f32 / size.1.max(1) as f32,
            particles: 0,
            time: 0.0,
            clock: 0.0,
            reveal: 0.0,
            sparkle: 0.0,
            last_beats: None,
            waves: Vec::with_capacity(MAX_WAVES + 1),
        }
    }

    fn ripple(&mut self, at: [f32; 2], strength: f32) {
        if strength <= 0.0 {
            return;
        }
        if self.waves.len() == MAX_WAVES {
            self.waves.remove(0);
        }
        self.waves.push([at[0], at[1], 0.0, strength]);
    }
}

/// A palette colour at full brightness, in the display values the shader mixes in.
fn vivid(c: Rgb) -> [f32; 4] {
    let mx = c[0].max(c[1]).max(c[2]).max(1e-3);
    let [r, g, b] = c.map(|v| linear_to_srgb((v / mx).clamp(0.0, 1.0)));
    [r, g, b, 0.0]
}

impl Scene for ParticleRays {
    fn resize(&mut self, _gpu: &GpuCtx, size: (u32, u32)) {
        self.aspect = size.0 as f32 / size.1.max(1) as f32;
    }

    fn params(&mut self, vis: &VisState, settings: &SceneSettings, p: &mut Params) {
        let s = &settings.rays;
        let dt = vis.dt;
        let energy = vis.energy.min(1.5);
        self.particles = s.particles.min(MAX_PARTICLES);
        self.clock += dt as f64;
        self.time += (dt * s.speed.max(0.0) * (0.7 + 1.3 * energy + 1.5 * vis.kick)) as f64;

        let scale = [s.spread * self.aspect.clamp(0.46, 1.0), s.length];
        let (sn, cs) = s.angle.to_radians().sin_cos();
        let source = [s.origin * self.aspect, 0.0];
        // Beam space (x across, y along) to the screen.
        let place = |x: f32, y: f32| {
            let (x, y) = (x * scale[0], y * scale[1]);
            [source[0] + cs * x + sn * y, source[1] + cs * y - sn * x]
        };

        for w in &mut self.waves {
            w[2] += dt * s.ripple_speed;
        }
        self.waves.retain(|w| w[2] < WAVE_SECONDS);

        let before = self.reveal;
        self.reveal = (vis.scene_time / INTRO_SECONDS).clamp(0.0, 1.0);
        if self.reveal < before {
            // Back on screen: whatever was left from last time is stale.
            self.waves.clear();
        } else if before < INTRO_RIPPLE && self.reveal >= INTRO_RIPPLE {
            self.ripple(place(0.0, 0.075), s.ripple);
        }

        // Beats stand in for clicks, once the light has come in.
        let beats = vis.beats();
        if self.last_beats.is_some_and(|b| b != beats) && self.reveal >= 1.0 {
            let at = match s.ripples {
                Ripples::Source => place(0.0, 0.075),
                Ripples::Scattered => {
                    // Golden-ratio steps, so spots spread out without repeating.
                    let n = (beats % 4096) as f32;
                    place(((n * 0.618_034).fract() - 0.5) * 0.4, 0.12 + 0.4 * (n * 0.754_878).fract())
                }
            };
            self.ripple(at, s.ripple * (0.3 + 0.6 * vis.kick.min(1.0)));
        }
        self.last_beats = Some(beats);

        // Highs stand in for the hovering cursor, wandering through the beam.
        let target = s.sparkle * (vis.treble * 1.1 + vis.hat * 0.7).min(1.3);
        self.sparkle += (target - self.sparkle) * (1.0 - (-dt / if target > self.sparkle { 0.04 } else { 0.18 }).exp());
        let c = self.clock;
        let spot = place(0.2 * (c * 0.53).sin() as f32 + 0.06 * (c * 1.31).sin() as f32, 0.4 + 0.2 * (c * 0.37 + 1.0).sin() as f32);

        let (tint, dust) = match s.colors {
            Colors::Album => {
                let pal = vis.palette();
                // Paler particles, or deep blues and reds would hardly show at this size.
                (vivid(pal[0]), vivid(pal[1]).map(|v| v + (1.0 - v) * 0.3))
            }
            Colors::Ember => {
                let [a, b] = EMBER.map(|c| c.map(|v| v as f32 / 255.0));
                ([a[0], a[1], a[2], 0.0], [b[0], b[1], b[2], 0.0])
            }
        };

        let mut waves = [[0.0; 4]; MAX_WAVES];
        for (slot, w) in waves.iter_mut().zip(&self.waves) {
            *slot = *w;
        }
        p.set(&RaysParams {
            source,
            scale,
            turn: [cs, sn],
            time: self.time as f32,
            clock: self.clock as f32,
            reveal: self.reveal,
            rays: s.rays.max(1) as f32,
            light: s.brightness * (0.75 + 0.4 * energy + 0.25 * vis.kick),
            wave_count: self.waves.len() as f32,
            size: s.particle_size,
            spectrum: s.spectrum,
            _pad: [0.0; 2],
            spot: [spot[0], spot[1], (s.sparkle_size * self.aspect.min(1.0)).max(1e-4), self.sparkle],
            tint,
            dust,
            waves,
        });
    }

    fn encode(&mut self, enc: &mut wgpu::CommandEncoder, f: &SceneFrame) {
        gpu::fullscreen_pass(enc, f.target, wgpu::LoadOp::Clear(wgpu::Color::BLACK), &self.beam, f.g0, None);
        if self.particles == 0 {
            return;
        }
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rays motes"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: f.target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.motes);
        pass.set_bind_group(0, f.g0, &[]);
        pass.draw(0..4, 0..self.particles);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_fit() {
        assert!(std::mem::size_of::<RaysParams>() <= super::super::PARAMS_BYTES);
        assert_eq!(std::mem::size_of::<RaysParams>() % 16, 0);
    }
}
