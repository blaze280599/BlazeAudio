// Scene: "Heatwave" — bands of heat rising from a source at one edge of the screen (or its
// centre), like a thermal camera on a fire: rings that climb away from the source in a fan,
// sharp and bright down the middle and thinning toward its sides, coloured through a ramp
// from black up to the brightest palette colour, with a little haze and film speckle.
//
// Audio: energy raises the heat and every beat surges the climb (in heatwave.rs) and sends a
// bright wave out through the rings; the spectrum spreads across the fan, bass down the middle
// and treble toward its sides; highs make the air shimmer. The intro grows the rings out from
// the source.

struct Params {
  origin: vec2f, scale: f32, angle: f32,
  spacing: f32, spread: f32, stretch: f32, sharpness: f32,
  heat: f32, fill: f32, haze: f32, grain: f32,
  seed: f32, shimmer: f32, flow: f32, time: f32,
  // x: how far the intro has grown, y: its leading edge's glow.
  intro: vec2f, fade: f32, count: f32,
  // x: where a beat wave has reached, y: its strength.
  waves: array<vec4f, 3>,
  // The ramp, dimmest to brightest (linear).
  colors: array<vec4f, 5>,
};

@group(0) @binding(3) var<uniform> P: Params;

fn hashu(v: u32) -> u32 {
  var x = v;
  x ^= x >> 16u;
  x *= 0x7feb352du;
  x ^= x >> 15u;
  x *= 0x846ca68bu;
  x ^= x >> 16u;
  return x;
}

fn hash_cell(p: vec2f, salt: u32) -> f32 {
  let c = vec2i(floor(p));
  let h = hashu(u32(c.x) * 0x9e3779b9u ^ hashu(u32(c.y) + 0x7f4a7c15u + salt));
  return f32(h) / 4294967295.0;
}

fn vnoise(p: vec2f) -> f32 {
  let i = floor(p);
  var f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  let a = hash_cell(i, 0u);
  let b = hash_cell(i + vec2f(1.0, 0.0), 0u);
  let c = hash_cell(i + vec2f(0.0, 1.0), 0u);
  let d = hash_cell(i + vec2f(1.0, 1.0), 0u);
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// From black up through the palette as v goes 0..1; alpha is how far off black it is.
fn heat_ramp(v: f32) -> vec4f {
  let x = clamp(v, 0.0, 1.0) * P.count;
  var c = vec3f(0.0);
  var keep = 1.0;
  let n = i32(P.count);
  for (var i = 0; i < n; i++) {
    let w = smoothstep(f32(i), f32(i) + 1.0, x);
    c = mix(c, P.colors[i].rgb, w);
    keep *= 1.0 - w;
  }
  return vec4f(c, 1.0 - keep);
}

fn feather(x: f32, w: f32) -> f32 {
  if (w <= 0.0) {
    return 1.0;
  }
  let t = clamp(min(x, 1.0 - x) / w, 0.0, 1.0);
  return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

@fragment
fn fs_heatwave(in: VsOut) -> @location(0) vec4f {
  let res = max(G.res, vec2f(1.0));
  // y up, as in the source this follows.
  let uv = vec2f(in.uv.x, 1.0 - in.uv.y);
  let t = P.time;

  var p = (uv - P.origin) * vec2f(res.x / res.y, 1.0) * P.scale;
  if (P.shimmer > 0.0) {
    let drift = vec2f(0.0, -P.flow);
    let n1 = vnoise(p * vec2f(6.0, 4.0) + drift) + 0.5 * vnoise(p * vec2f(13.0, 9.0) + drift * 1.7 + 17.0);
    let n2 = vnoise(p * vec2f(5.0, 7.0) + drift * 1.3 + 31.0);
    p += P.shimmer * vec2f(0.02 * (n1 - 0.75), 0.01 * (n2 - 0.5));
  }
  let ca = cos(P.angle);
  let sa = sin(P.angle);
  p = vec2f(ca * p.x - sa * p.y, sa * p.x + ca * p.y);
  let q = p * vec2f(P.stretch, 1.0);
  let r = length(q);
  let th = atan2(q.x, q.y);

  let rise = pow(max(r, 1e-4), 0.65) * 6.5;
  let f = fract(rise / P.spacing - t * 0.15);
  // Rings climb quickly and fall away slowly.
  let sp = select(0.5 + 0.5 * (f - 0.6) / 0.4, 0.5 * f / 0.6, f < 0.6);

  let ang = exp(-pow(abs(th) / (0.68 * P.spread), 2.4));
  let wave = pow(max(sin(PI * sp), 0.0), (1.6 + 2.6 * (1.0 - ang)) * P.sharpness);

  var amp = 0.55 + 0.10 * smoothstep(0.14, 0.28, r) + 0.10 * smoothstep(0.28, 0.43, r)
    + 0.13 * smoothstep(0.43, 0.63, r) + 0.12 * smoothstep(0.63, 0.85, r);
  let core = smoothstep(0.02, 0.12, r);
  amp *= core;

  // Spectrum across the fan: bass down the middle, treble toward its sides.
  let spec = band(abs(th) / (0.68 * P.spread * 1.6));
  let floorv = P.fill * smoothstep(0.45, 0.85, r);
  var v = amp * ang * mix(wave, 1.0, floorv) * (0.75 + 0.7 * spec);
  let ht = th / P.spread;
  v += P.haze * exp(-ht * ht) * smoothstep(0.03, 0.3, r);
  v *= P.heat;

  for (var k = 0; k < 3; k++) {
    let pulse = P.waves[k];
    if (pulse.y <= 0.0) {
      continue;
    }
    let d = rise - pulse.x;
    v += pulse.y * exp(-d * d / 0.2) * ang * core * mix(0.35, 1.0, wave);
  }
  v *= 1.0 - smoothstep(P.intro.x - 1.1, P.intro.x, rise);
  let lead = (rise - P.intro.x + 0.45) / 0.4;
  v += P.intro.y * exp(-lead * lead) * ang * core * mix(0.3, 1.0, wave) * 0.5;

  var ink = heat_ramp(v);
  ink *= feather(uv.x, P.fade * 0.34) * feather(uv.y, P.fade * 0.44);
  let speck = (hash_cell(in.pos.xy, u32(P.seed) * 0x632be5abu) - 0.5) * P.grain;
  let col = max(ink.rgb + speck * ink.a * ink.rgb, vec3f(0.0));
  return vec4f(col * G.intensity * 1.6, 1.0);
}
