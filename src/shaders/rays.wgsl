// Scene: "Particle Rays" — a fan of light shafts falling from a source on the top edge, as if
// through a moving slatted aperture, with thousands of fine motes drifting in it that catch the
// light as they cross a shaft and go dark between them.
//
// Audio: each shaft follows its part of the spectrum, bass down the middle and treble toward the
// sides; energy brightens the light and hurries the drift, and beats flash it (in rays.rs). Every
// beat also sends a ripple out that bends the shafts and throws the motes aside, and highs light a
// patch of sparkling motes that wanders through the beam. The intro pours the light in from the top.
//
// Passes: fs_rays (the shafts, full screen), vs_mote/fs_mote (one instanced quad per mote, added
// on top). Positions are in units of the screen height, y down; `p` is the same in beam space,
// with the source at 0,0 and y along the beam. Colours are mixed in display (sRGB) values, as the
// original does, and decoded at the end.

struct Params {
  source: vec2f, scale: vec2f,
  // Cosine and sine of the tilt.
  turn: vec2f, time: f32, clock: f32,
  reveal: f32, rays: f32, light: f32, wave_count: f32,
  size: f32, spectrum: f32, _pad0: f32, _pad1: f32,
  // The sparkling patch: position, radius, strength.
  spot: vec4f,
  // Display (sRGB) values.
  tint: vec4f, dust: vec4f,
  // Ripples: origin, age, strength.
  waves: array<vec4f, 6>,
};

@group(0) @binding(3) var<uniform> P: Params;

fn bell(x: f32) -> f32 {
  return exp(-x * x);
}

fn hash(n: f32) -> f32 {
  var v = fract(vec3f(n) * vec3f(0.1031, 0.11369, 0.13787));
  v += dot(v, v.yzx + 19.19);
  return fract((v.x + v.y) * v.z);
}

fn to_screen(p: vec2f) -> vec2f {
  return vec2f(P.turn.x * p.x + P.turn.y * p.y, P.turn.x * p.y - P.turn.y * p.x);
}

fn to_beam(p: vec2f) -> vec2f {
  return vec2f(P.turn.x * p.x - P.turn.y * p.y, P.turn.y * p.x + P.turn.x * p.y);
}

// Display values to linear. Gentler than the sRGB curve, to make up for the tonemap darkening shadows.
fn decode(c: vec3f) -> vec3f {
  return pow(max(c, vec3f(0.0)), vec3f(1.7)) * 1.15;
}

// The light through a moving aperture. Each slit has a fine core and a diffuse shoulder.
fn aperture(p: vec2f) -> f32 {
  var x = p.x * P.rays / (0.52 * max(0.45, 1.0 + 2.15 * p.y));
  x += 0.19 * sin(1.72 * x + 3.8) + 0.08 * sin(3.1 * x + 0.24 * P.time) - 0.16;
  let slit = floor(x + 0.5);
  let seed = hash(slit + 24.0);
  let shift = 0.09 * sin(slit * 4.1 + P.time * 0.24) + 0.065 * sin(P.time * 0.51 + seed * 31.0);
  let d = x - slit - shift;
  let shaft = bell(d / (0.14 + 0.2 * seed)) + 0.29 * bell((d - 0.14) * 7.0);
  let flutter = 0.7 + 0.30 * sin(P.time * 0.46 + seed * 47.0);
  let edge = 1.0 - smoothstep(0.3, 0.50, abs(x) / P.rays);
  let fringes = 1.0 - smoothstep(0.31, 0.49, abs(x - slit));
  let level = mix(1.0, 0.6 + 1.2 * band(abs(slit) * 2.0 / P.rays), P.spectrum);
  return shaft * flutter * (0.58 + seed) * edge * fringes * level;
}

fn illumination(p: vec2f, shafts: f32) -> f32 {
  let y = max(p.y, 0.0);
  let a = bell(p.x / (0.127 + 0.035 * y));
  let b = bell(p.x / (0.249 + 0.105 * y));
  let c = bell(p.x / (0.65 + 0.06 * y));
  let column = 0.71 * a * bell(y * 3.88) + 0.30 * b * bell(y * 1.83) + 0.088 * c * bell(y * 1.79);
  var plume = 0.24 * bell(p.x / (0.056 + 0.108 * y)) * bell((y - 0.36) * 3.47);
  plume += 0.066 * bell(p.x / 0.19) * bell((y - 0.69) * 6.2);
  plume += 0.043 * bell(p.x / 0.08) * bell((y - 0.46) * 12.0);
  let fan = bell(p.x / (0.208 + 0.34 * y));
  let contrast = 0.33 - 0.17 * bell(p.x / (0.060 + 0.14 * y));
  let streaks = (shafts - 0.19) * contrast * bell(y * 4.65) * fan;
  return max(0.0, column + plume + streaks) * smoothstep(-0.2, 0.0, p.y) * (1.0 - smoothstep(0.83, 1.1, y));
}

// The intro: a front of light running down the beam, with a flare at the source as it starts.
fn opening(y: f32) -> f32 {
  let elapsed = P.reveal * 1.6;
  let front = smoothstep(-0.065, 0.57, elapsed - max(y, 0.0) * 0.395);
  let ignition = 0.21 * bell((elapsed - 0.12) / 0.12) * bell(y / 0.067);
  return mix(front + ignition, 1.0, smoothstep(0.4, 0.625, elapsed)) * smoothstep(0.0, 0.075, P.reveal);
}

@fragment
fn fs_rays(in: VsOut) -> @location(0) vec4f {
  let point = in.pos.xy * G.inv_res.y;
  var bend = vec2f(0.0);
  var pulse = 0.0;
  for (var i = 0; i < i32(P.wave_count); i++) {
    let w = P.waves[i];
    let delta = point - w.xy;
    let r = length(delta);
    let t = w.z - r / 1.38;
    if (t < -0.25 || t > 0.45) {
      continue;
    }
    let attenuation = exp(-1.75 * r);
    let strength = w.w * attenuation;
    // Bend the shafts away from the ripple's origin, with a slight recoil behind the front.
    let phase = (t - 0.032) * 11.8;
    let bow = (1.0 - 1.18 * phase) * bell(phase) * smoothstep(0.0, 0.045, w.z);
    bend += delta * (0.0188 * strength * bow / max(r, 0.03));
    pulse += strength * attenuation * bell((t - 0.08) * 8.0) * smoothstep(-0.06, 0.04, t);
  }
  let p = to_beam(point - P.source - bend) / P.scale;
  let energy = illumination(p, aperture(p)) * opening(p.y) * P.light * (1.0 + 0.39 * pulse);
  let y = max(0.0, p.y);
  let hot = bell(p.x / (0.079 + 0.08 * y)) * (0.147 + 0.30 * smoothstep(0.79, 1.58, energy));
  let scatter = 0.056 * smoothstep(0.025, 0.48, y) * bell(p.x / (0.18 + 0.09 * y));
  let tint = P.tint.rgb;
  let chroma = tint * mix(tint, vec3f(1.0), 0.40 + 0.5 * smoothstep(0.0, 0.75, energy));
  let rgb = energy * mix(chroma, vec3f(1.0), 0.78 * hot + scatter);
  return vec4f(decode(rgb), 1.0);
}

struct MoteOut {
  @builtin(position) pos: vec4f,
  @location(0) q: vec2f,
  @location(1) @interpolate(flat) color: vec3f,
  @location(2) @interpolate(flat) power: f32,
  // 1 for a sharp mote, 0 for one far out of focus.
  @location(3) @interpolate(flat) sharp: f32,
};

@vertex
fn vs_mote(@builtin(vertex_index) vi: u32, @builtin(instance_index) inst: u32) -> MoteOut {
  let id = f32(inst) + 1.0;
  let phase = hash(id + 50231.0) * TAU;
  let depth = hash(id + 981.0) * 2.0 - 1.0;
  let z = depth * depth;
  let y = fract(hash(id * 1.21) + P.time * (0.0019 + 0.0013 * depth)) * 1.24 - 0.12;
  let radius = sqrt(-2.0 * log(max(0.00001, hash(id + 7777.0))));
  var x = radius * cos(phase) * (0.155 + 0.01 * y + 0.11 * z);
  x *= 1.0 - 0.37 * bell((y - 0.40) * 5.0) * (1.0 - z);
  var p = vec2f(x, y);
  p.x += 0.018 * sin(16.0 * y + 6.0 * depth + 0.4 * P.time) * cos(39.0 * x + depth);
  p.y += 0.011 * cos(24.0 * x + 0.31 * P.time) * sin(43.0 * y + 7.0 * depth);
  let drift = vec2f(sin(P.time * 0.39 + y * 18.0 + phase), cos(P.time * 0.26 + x * 25.0 + phase));
  p += (0.01 + 0.018 * z) * drift;
  var point = P.source + to_screen(p * P.scale);

  let seed = hash(id + 2488.0);
  let twinkle = 0.5 + 0.5 * sin(P.time * (1.2 + 2.1 * seed) + phase * 7.0);
  let offset = point - P.spot.xy;
  let lit_up = 0.68 * P.spot.w * (1.0 - smoothstep(0.0, P.spot.z, length(offset)));
  let flicker = 0.5 + 0.5 * sin(P.clock * (14.0 + seed * 22.0) + phase);
  point += lit_up * (0.038 * offset + 0.003 * vec2f(sin(P.clock * 10.0 + phase), cos(P.clock * 7.0 + phase)));

  var velocity = vec2f(0.0);
  var flash = 0.0;
  var displacement = vec2f(0.0);
  for (var i = 0; i < i32(P.wave_count); i++) {
    let w = P.waves[i];
    let delta = point - w.xy;
    let r = max(length(delta), 0.00001);
    let t = (w.z - r / (1.38 + 0.26 * depth)) / 0.24;
    if (t <= 0.0 || t > 4.5) {
      continue;
    }
    let dir = delta / r;
    let strength = w.w * exp(-3.1 * r) * (0.94 + 0.38 * depth + 0.2 * drift.y);
    // The derivative of the radial displacement sets the motion blur.
    let envelope = strength * exp(1.0 - t) * (1.0 - smoothstep(2.2, 4.5, t));
    let onset = smoothstep(0.0, 0.08, t);
    displacement += dir * (0.101 * t * envelope);
    velocity += dir * (0.0046 * (1.0 - t) * envelope * onset);
    flash += max(0.0, envelope * (1.0 - t)) * onset;
  }
  point += displacement;
  let trail = vec2f(0.00048 * drift.x, 0.00041 * sin(phase * 11.0)) + velocity;

  let shafts = aperture(p);
  let beam = illumination(p, shafts);
  let lit = (0.34 + 0.66 * bell(p.x / (0.17 + 0.25 * max(0.0, p.y)))) * (1.0 - smoothstep(0.53, 1.03, p.y));
  var power = (0.16 + 1.05 * beam + 0.64 * lit + shafts * 0.58) * smoothstep(-0.095, 0.03, p.y)
    * (1.0 - smoothstep(0.78, 1.03, p.y)) * bell((p.y - 0.36) * 1.6);
  power *= smoothstep(0.0, 0.13, P.reveal * 1.6 - 0.43 * max(p.y, 0.0) - 0.15 * seed);
  power *= (0.09 + 0.41 * seed * seed + 0.52 * pow(seed, 16.0)) * (0.54 + 0.46 * twinkle);
  power *= 0.22 + 0.44 * smoothstep(0.02, 0.24, p.y) + 0.49 * smoothstep(0.5, 0.8, p.y);
  // Motes above the source would make this width cross zero, but they're faded out by then.
  power *= max(0.0, 0.855 + 0.82 * shafts - 0.40 * bell(p.x / (0.035 + 0.07 * max(p.y, -0.2))) * bell(p.y * 3.0));
  power *= 1.0 + 0.43 * bell((p.y - 0.21) * 6.0) * bell((abs(p.x) - 0.13) * 12.0);
  power *= P.light * (1.0 + 3.2 * lit_up * flicker * flicker * flicker + 0.12 * flash);
  // Motes thrown by a ripple light up as they pass through shafts and fall into shadow.
  let motion = smoothstep(0.0008, 0.005, length(velocity));
  if (motion > 0.0) {
    let shifted = p + to_beam(displacement) / P.scale;
    let glint = illumination(shifted, aperture(shifted));
    power *= mix(1.0, 0.16 + 0.80 * smoothstep(0.025, 0.73, glint), motion);
  }

  let blur = z * z * z * z * z;
  let width = P.size * (0.00043 + 0.00079 * hash(id + 521.0) + 0.0001 * seed + 0.0064 * blur);
  let sigma = max(0.60 * G.inv_res.y, width);
  let streak = length(trail);
  let major = sigma + streak;
  power *= (0.88 / (1.0 + 6.0 * blur)) * min(1.0, width / sigma) * pow(sigma / major, 0.91);
  var color = mix(P.tint.rgb, P.dust.rgb, 0.60 + 0.40 * seed);
  color = mix(color, vec3f(1.0), 0.49 * bell(p.x / 0.067) * smoothstep(0.09, 0.32, p.y));
  color = mix(color, vec3f(1.0), min(0.86, 0.32 * power + 0.35 * lit_up * flicker));

  let along = select(vec2f(1.0, 0.0), trail / max(streak, 1e-7), streak > 1e-7);
  let across = vec2f(-along.y, along.x);
  // Trim the transparent margins of dim motes before they're rasterized.
  let extent = min(5.0, 3.4 + 6.0 * power);
  let q = (vec2f(f32(vi & 1u), f32(vi >> 1u)) * 2.0 - 1.0) * extent;
  point += along * (q.x * major) + across * (q.y * sigma);

  var o: MoteOut;
  o.pos = vec4f(point * vec2f(2.0 * G.res.y * G.inv_res.x, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
  o.q = q;
  o.color = color;
  o.power = power;
  o.sharp = 1.0 - blur;
  return o;
}

@fragment
fn fs_mote(in: MoteOut) -> @location(0) vec4f {
  let d = dot(in.q, in.q);
  let soft = 0.54 * (1.0 - smoothstep(0.36, 1.7, d));
  let spot = mix(soft, exp(-0.72 * d), in.sharp);
  let energy = max(0.0, in.power * (spot + 0.155 * exp(-0.14 * d)));
  let color = mix(in.color * in.color, in.color, spot);
  // Light adds up here, where the original adds display values; decoding the energy as well would
  // lose the dim motes, so it stays as it is.
  return vec4f(decode(color) * min(energy, 2.0) * 1.3, 0.0);
}
