//! Heatwave: rings of heat climbing away from a source in a fan, coloured through a ramp, in
//! one full-screen pass. The climb is integrated here so beats can surge it without the rings
//! jumping, and each beat sends a wave out through them.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

use super::{Params, Scene, SceneConfig, SceneFrame, SceneSettings};
use crate::gpu::{self, GpuCtx, HDR_FORMAT};
use crate::palette::{luminance, srgb_to_linear};
use crate::ui::widgets::{choice, knob, num, PCT};
use crate::ui::Tokens;
use crate::vis::VisState;

/// Beat waves alive at once. Must match the `waves` array in heatwave.wgsl.
const MAX_WAVES: usize = 3;
const WAVE_SECONDS: f32 = 2.8;
const INTRO_SECONDS: f32 = 3.4;
/// The component's own colours (sRGB), dimmest to brightest along the ramp.
const HEATWAVE_COLORS: [[u8; 3]; 5] = [[0x4a, 0x3a, 0x9c], [0x8e, 0xb2, 0xea], [0x6e, 0x8c, 0x3c], [0xd6, 0xf2, 0xef], [0xf2, 0xd4, 0x8c]];

/// Where the heat rises from.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Source {
    Bottom,
    Top,
    Left,
    Right,
    Center,
}

/// What the ramp is made of.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Colors {
    /// The album palette, sorted by brightness.
    Album,
    /// The fixed violet, blue, olive, mint and gold of the effect this follows.
    Heatwave,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub source: Source,
    pub colors: Colors,
    /// Extra turn of the fan, in degrees.
    pub tilt: f32,
    pub spacing: f32,
    pub spread: f32,
    pub stretch: f32,
    pub sharpness: f32,
    pub heat: f32,
    pub fill: f32,
    pub haze: f32,
    pub shimmer: f32,
    pub speed: f32,
    pub grain: f32,
    pub fade: f32,
    /// Replaces the app-wide film grain while this scene is on screen.
    pub film_grain: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: Source::Bottom,
            colors: Colors::Album,
            tilt: 0.0,
            spacing: 1.0,
            spread: 1.0,
            stretch: 1.0,
            sharpness: 1.0,
            heat: 1.0,
            fill: 0.3,
            haze: 0.25,
            shimmer: 0.0,
            speed: 1.0,
            grain: 0.25,
            fade: 0.0,
            film_grain: super::FILM_GRAIN_MAX,
        }
    }
}

impl SceneConfig for Settings {
    fn ui(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        let d = Self::default();
        let sources = [(Source::Bottom, "Bottom"), (Source::Top, "Top"), (Source::Left, "Left"), (Source::Right, "Right"), (Source::Center, "Centre")];
        choice(ui, t, "Source", &mut self.source, d.source, &sources);
        choice(ui, t, "Colours", &mut self.colors, d.colors, &[(Colors::Album, "Album"), (Colors::Heatwave, "Heatwave")]);
        knob(ui, t, "Tilt", &mut self.tilt, d.tilt, -180.0..=180.0, num(0, "°"));
        knob(ui, t, "Spacing", &mut self.spacing, d.spacing, 0.2..=4.0, num(2, "×"));
        knob(ui, t, "Spread", &mut self.spread, d.spread, 0.1..=6.0, num(2, "×").log());
        knob(ui, t, "Stretch", &mut self.stretch, d.stretch, 0.25..=4.0, num(2, "×").log());
        knob(ui, t, "Sharpness", &mut self.sharpness, d.sharpness, 0.1..=6.0, num(2, "×").log());
        knob(ui, t, "Heat", &mut self.heat, d.heat, 0.0..=4.0, num(2, "×"));
        knob(ui, t, "Fill", &mut self.fill, d.fill, 0.0..=1.0, PCT);
        knob(ui, t, "Haze", &mut self.haze, d.haze, 0.0..=1.0, PCT);
        knob(ui, t, "Shimmer", &mut self.shimmer, d.shimmer, 0.0..=2.0, num(2, ""));
        knob(ui, t, "Speed", &mut self.speed, d.speed, -4.0..=4.0, num(2, "×"));
        knob(ui, t, "Grain", &mut self.grain, d.grain, 0.0..=1.0, PCT);
        knob(ui, t, "Edge fade", &mut self.fade, d.fade, 0.0..=1.0, PCT);
    }

    fn randomize(&mut self, r: &mut dyn FnMut(f32, f32) -> f32) {
        // Mostly from below, as heat goes.
        self.source = [Source::Bottom, Source::Bottom, Source::Top, Source::Left, Source::Right, Source::Center][(r(0.0, 6.0) as usize).min(5)];
        self.tilt = if r(0.0, 1.0) < 0.6 { 0.0 } else { r(-30.0, 30.0).round() };
        self.spacing = r(0.6, 1.8);
        self.spread = 0.6 * 4f32.powf(r(0.0, 1.0));
        self.stretch = r(0.7, 1.5);
        self.sharpness = 0.6 * 4f32.powf(r(0.0, 1.0));
        self.heat = r(0.8, 1.4);
        self.fill = r(0.0, 0.6);
        self.haze = r(0.0, 0.5);
        self.shimmer = r(0.0, 1.0);
        self.speed = r(0.6, 1.8);
        self.grain = r(0.0, 0.4);
        self.fade = r(0.0, 0.6);
        self.film_grain = r(0.6, super::FILM_GRAIN_MAX);
    }
}

/// Must match `Params` in heatwave.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HeatParams {
    origin: [f32; 2],
    scale: f32,
    angle: f32,
    spacing: f32,
    spread: f32,
    /// Horizontal squeeze of the rings (0.68 / stretch).
    stretch: f32,
    sharpness: f32,
    heat: f32,
    fill: f32,
    haze: f32,
    grain: f32,
    /// Frame counter for the speckle, wrapped.
    seed: f32,
    shimmer: f32,
    /// Shimmer clock.
    flow: f32,
    /// Climb clock, surged by beats.
    time: f32,
    intro: [f32; 2],
    fade: f32,
    /// Colours in the ramp.
    count: f32,
    waves: [[f32; 4]; MAX_WAVES],
    colors: [[f32; 4]; 5],
}

/// A beat wave: when it started (scene clock) and how strong it was.
#[derive(Clone, Copy)]
struct Wave {
    start: f32,
    strength: f32,
}

pub struct Heatwave {
    pipe: wgpu::RenderPipeline,
    aspect: f32,
    clock: f32,
    time: f32,
    flow: f32,
    surge: f32,
    frame: u32,
    last_beats: u32,
    waves: Vec<Wave>,
}

impl Heatwave {
    pub fn new(gpu: &GpuCtx, size: (u32, u32)) -> Self {
        let m = gpu.module("heatwave", include_str!("../shaders/heatwave.wgsl"));
        Self {
            pipe: gpu.fullscreen(&gpu.layout(false), &m, "fs_heatwave", HDR_FORMAT, None),
            aspect: size.0 as f32 / size.1.max(1) as f32,
            clock: 0.0,
            time: 0.0,
            flow: 0.0,
            surge: 0.0,
            frame: 0,
            last_beats: 0,
            waves: Vec::with_capacity(MAX_WAVES + 1),
        }
    }
}

/// Origin (0..1, y up), turn and scale that put the source at `source`.
fn place(source: Source, aspect: f32) -> ([f32; 2], f32, f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    match source {
        Source::Bottom => ([0.5, 0.08], 0.0, 1.0),
        Source::Top => ([0.5, 0.92], PI, 1.0),
        Source::Left => ([0.08, 0.5], FRAC_PI_2, 1.0 / aspect),
        Source::Right => ([0.92, 0.5], -FRAC_PI_2, 1.0 / aspect),
        Source::Center => ([0.5, 0.5], 0.0, 1.84),
    }
}

impl Scene for Heatwave {
    fn resize(&mut self, _gpu: &GpuCtx, size: (u32, u32)) {
        self.aspect = size.0 as f32 / size.1.max(1) as f32;
    }

    fn params(&mut self, vis: &VisState, settings: &SceneSettings, p: &mut Params) {
        let s = &settings.heatwave;
        let dt = vis.dt;
        self.clock += dt;
        self.frame = (self.frame + 1) % 4096;

        // Each beat surges the climb and sends a wave out, as a click does in the original.
        let beats = vis.beats();
        if beats != self.last_beats {
            self.last_beats = beats;
            self.surge = (self.surge + 0.6).min(1.5);
            self.waves.push(Wave { start: self.clock, strength: 0.6 + 0.6 * vis.energy.min(1.0) });
            if self.waves.len() > MAX_WAVES {
                self.waves.remove(0);
            }
        }
        let clock = self.clock;
        self.waves.retain(|w| clock - w.start < WAVE_SECONDS);
        self.surge *= (-dt / 0.6).exp();
        self.time += dt * s.speed * (1.0 + self.surge * 2.5 + vis.energy * 0.5);
        self.flow += dt * (0.7 + s.speed.abs() * 0.3);

        let mut waves = [[0.0; 4]; MAX_WAVES];
        for (slot, w) in waves.iter_mut().zip(&self.waves) {
            let age = clock - w.start;
            let life = (1.0 - age / WAVE_SECONDS).clamp(0.0, 1.0);
            *slot = [-0.4 + age * 3.8, 0.7 * life.powf(1.6) * w.strength, 0.0, 0.0];
        }

        let mut colors = [[0.0; 4]; 5];
        let count = match s.colors {
            Colors::Album => {
                let mut ramp = vis.palette();
                ramp.sort_by(|a, b| luminance(*a).total_cmp(&luminance(*b)));
                for (slot, c) in colors.iter_mut().zip(ramp) {
                    *slot = [c[0], c[1], c[2], 0.0];
                }
                ramp.len()
            }
            Colors::Heatwave => {
                for (slot, c) in colors.iter_mut().zip(HEATWAVE_COLORS) {
                    *slot = [srgb_to_linear(c[0] as f32 / 255.0), srgb_to_linear(c[1] as f32 / 255.0), srgb_to_linear(c[2] as f32 / 255.0), 0.0];
                }
                HEATWAVE_COLORS.len()
            }
        };

        let intro = (vis.scene_time / INTRO_SECONDS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - intro) * (1.0 - intro);
        let (origin, angle, scale) = place(s.source, self.aspect);
        p.set(&HeatParams {
            origin,
            scale,
            angle: angle + s.tilt.to_radians(),
            spacing: s.spacing,
            spread: s.spread,
            stretch: 0.68 / s.stretch,
            sharpness: s.sharpness,
            // Quiet music runs cooler.
            heat: s.heat * (0.75 + vis.energy * 0.5),
            fill: s.fill,
            haze: s.haze * 0.1,
            grain: s.grain,
            seed: self.frame as f32,
            shimmer: s.shimmer + vis.treble * 0.8 + vis.hat * 0.4,
            flow: self.flow,
            time: self.time,
            intro: if intro >= 1.0 { [1000.0, 0.0] } else { [-0.6 + eased * 10.6, 1.0 - eased] },
            fade: s.fade,
            count: count as f32,
            waves,
            colors,
        });
    }

    fn encode(&mut self, enc: &mut wgpu::CommandEncoder, f: &SceneFrame) {
        gpu::fullscreen_pass(enc, f.target, wgpu::LoadOp::Clear(wgpu::Color::BLACK), &self.pipe, f.g0, None);
    }
}
