//! Neon Tunnel: a flight down a bending tunnel of light rings, in one full-screen pass. The
//! distance travelled and the spin are integrated here, so the music can speed them up without
//! the walls jumping.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

use super::{Params, Scene, SceneConfig, SceneFrame, SceneSettings};
use crate::gpu::{self, GpuCtx, HDR_FORMAT};
use crate::ui::widgets::{choice, knob, num, PCT};
use crate::ui::Tokens;
use crate::vis::VisState;

/// Distance after which the walls repeat exactly. Must match `WRAP` in tunnel.wgsl.
const TRAVEL_WRAP: f32 = 640.0;

/// Cross-section of the tunnel.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Shape {
    Round,
    Hexagon,
    Square,
    Triangle,
}

impl Shape {
    /// Sides of the polygon, 0 for a circle.
    fn sides(self) -> f32 {
        match self {
            Shape::Round => 0.0,
            Shape::Hexagon => 6.0,
            Shape::Square => 4.0,
            Shape::Triangle => 3.0,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shape: Shape,
    pub speed: f32,
    /// Spin, either way; it also winds the rings into a spiral.
    pub twist: f32,
    /// How much the tunnel winds about.
    pub bend: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { shape: Shape::Hexagon, speed: 1.0, twist: 0.25, bend: 0.5 }
    }
}

impl SceneConfig for Settings {
    fn ui(&mut self, ui: &mut egui::Ui, t: &Tokens) {
        let d = Self::default();
        let shapes = [(Shape::Round, "Round"), (Shape::Hexagon, "Hex"), (Shape::Square, "Square"), (Shape::Triangle, "Tri")];
        choice(ui, t, "Shape", &mut self.shape, d.shape, &shapes);
        knob(ui, t, "Speed", &mut self.speed, d.speed, 0.25..=3.0, num(2, "×"));
        knob(ui, t, "Twist", &mut self.twist, d.twist, -1.0..=1.0, num(2, ""));
        knob(ui, t, "Bend", &mut self.bend, d.bend, 0.0..=1.0, PCT);
    }

    fn randomize(&mut self, r: &mut dyn FnMut(f32, f32) -> f32) {
        self.shape = [Shape::Round, Shape::Hexagon, Shape::Square, Shape::Triangle][(r(0.0, 4.0) as usize).min(3)];
        self.speed = r(0.6, 1.8);
        self.twist = r(-0.6, 0.6);
        self.bend = r(0.1, 0.9);
    }
}

/// Must match `Params` in tunnel.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TunnelParams {
    sides: f32,
    /// Distance flown, in tunnel radii (wrapped).
    travel: f32,
    /// Spin angle in radians (wrapped).
    spin: f32,
    twist: f32,
    bend: f32,
    _pad: [f32; 3],
}

pub struct NeonTunnel {
    pipe: wgpu::RenderPipeline,
    travel: f32,
    spin: f32,
}

impl NeonTunnel {
    pub fn new(gpu: &GpuCtx) -> Self {
        let m = gpu.module("tunnel", include_str!("../shaders/tunnel.wgsl"));
        Self { pipe: gpu.fullscreen(&gpu.layout(false), &m, "fs_tunnel", HDR_FORMAT, None), travel: 0.0, spin: 0.0 }
    }
}

impl Scene for NeonTunnel {
    fn params(&mut self, vis: &VisState, settings: &SceneSettings, p: &mut Params) {
        let s = &settings.tunnel;
        // Cruise when it's quiet, rush with the music, and lunge forward on each beat.
        self.travel += vis.dt * s.speed * (1.2 + vis.energy * 2.6 + vis.kick * 4.0);
        self.spin += vis.dt * s.twist * (0.35 + vis.energy * 0.5);
        // Wrapped where every pattern in the shader repeats, so the walls never jump.
        self.travel %= TRAVEL_WRAP;
        self.spin %= std::f32::consts::TAU;
        p.set(&TunnelParams { sides: s.shape.sides(), travel: self.travel, spin: self.spin, twist: s.twist, bend: s.bend, _pad: [0.0; 3] });
    }

    fn encode(&mut self, enc: &mut wgpu::CommandEncoder, f: &SceneFrame) {
        gpu::fullscreen_pass(enc, f.target, wgpu::LoadOp::Clear(wgpu::Color::BLACK), &self.pipe, f.g0, None);
    }
}
