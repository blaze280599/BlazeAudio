// Scene: "Neon Glyphs" — a slab of glowing characters floating in the dark, seen at a tilt
// through a perspective camera. The slab is a 3D grid of cells marched per pixel; a few cells
// in each light up for a while with a glyph that keeps scrambling, then fade and hand over to
// another. The slab drifts upward, sways, fades out at the edges and leaves short trails.
//
// Audio: energy and beats speed the drift (in glyphs.rs); every beat sends a burst ring out
// from a random spot across the slab, lighting and whitening the glyphs it passes; the spectrum
// brightens columns, bass in the middle and treble toward the sides; hats speed the scramble
// and make glyphs flicker. The intro switches the glyphs on from the centre outward.

struct Params {
  cell: f32, focal: f32, depth: f32, time: f32,
  glyph_time: f32, density: f32, flicker: f32, span: f32,
  count: f32, cols: f32, rows: f32, bursts: f32,
  blend: f32, fade: f32, aberration: f32, power: f32,
  // Plane basis: U, V across the slab, N through it.
  u: vec4f, v: vec4f, n: vec4f,
  // xy: centre in cells, z: age in seconds.
  burst: array<vec4f, 4>,
  // 16 bands, low to high, averaged from the 64 (a uniform is far cheaper to read in the march).
  bands: array<vec4f, 4>,
};

@group(0) @binding(3) var<uniform> P: Params;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var prev: texture_2d<f32>;

// Longest march through the slab, in half-cell steps.
const MAX_STEPS: f32 = 56.0;
const BURST_SECONDS: f32 = 1.6;
const INTRO_SECONDS: f32 = 2.4;

fn h31(q: vec3f) -> f32 {
  var p = fract(q * vec3f(0.1031, 0.1030, 0.0973));
  p += dot(p, p.yxz + 33.33);
  return fract((p.x + p.y) * p.z);
}

fn h33(q: vec3f) -> vec3f {
  var p = fract(q * vec3f(0.1031, 0.1030, 0.0973));
  p += dot(p, p.yxz + 33.33);
  return fract((p.xxy + p.yxx) * p.zyx);
}

// One of the four palette colours.
fn pick(h: f32) -> vec3f {
  return pal(i32(min(floor(h * 4.0), 3.0)));
}

// Coverage of glyph `id` (0..1) at `local` (0..1, y up), blocky on a 14x14 grid.
fn glyph(id: f32, local: vec2f, lod: f32) -> f32 {
  let q = (floor(clamp(local, vec2f(0.0), vec2f(0.999)) * 14.0) + 0.5) / 14.0;
  let index = min(floor(id * P.count), P.count - 1.0);
  let column = index - P.cols * floor(index / P.cols);
  let row = floor(index / P.cols);
  let uv = vec2f((column + q.x) / P.cols, (row + 1.0 - q.y) / P.rows);
  return textureSampleLevel(atlas, samp_clamp, uv, lod).r;
}

// The spectrum at x (0..1), from `P.bands`.
fn slab_band(x: f32) -> f32 {
  let f = min(x, 1.0) * 15.0;
  let i = u32(f);
  let j = min(i + 1u, 15u);
  return mix(P.bands[i >> 2u][i & 3u], P.bands[j >> 2u][j & 3u], fract(f));
}

// Strength of burst `k`'s expanding ring at `cell`.
fn burst_ring(k: vec4f, cell: vec3f) -> f32 {
  let reach = length(cell.xy + 0.5 - k.xy) - k.z * 16.0;
  let fade = 1.0 - k.z / BURST_SECONDS;
  return exp(-reach * reach / 5.0) * fade * fade;
}

fn glyphs(frag: vec2f) -> vec3f {
  let res = G.res;
  var p = (frag - 0.5 * res) / res.y;
  p.y = -p.y;
  let rd = normalize(vec3f(p, -P.focal));
  let U = P.u.xyz;
  let V = P.v.xyz;
  let N = P.n.xyz;
  let C = vec3f(0.0, 0.0, -P.focal);
  let half_depth = 0.5 * P.depth * P.cell;
  let dn = dot(rd, N);
  let cn = dot(C, N);
  var t_near = 0.0;
  var t_far = 40.0 * P.focal;
  if (abs(dn) > 1e-5) {
    let ta = (cn - half_depth) / dn;
    let tb = (cn + half_depth) / dn;
    t_near = max(min(ta, tb), 0.0);
    t_far = max(ta, tb);
  } else if (abs(cn) > half_depth) {
    return vec3f(0.0);
  }
  if (t_far <= t_near) {
    return vec3f(0.0);
  }
  let step_len = 0.5 * P.cell;
  let count = i32(min(ceil((t_far - t_near) / step_len), MAX_STEPS));
  let right = normalize(cross(rd, vec3f(0.0, 1.0, 0.0)));
  let up = cross(right, rd);
  let jitter = fract(52.9829189 * fract(dot(frag, vec2f(0.06711056, 0.00583715))));
  let t0 = t_near + step_len * jitter;
  let p0 = rd * t0 - C;
  var l = vec3f(dot(p0, U), dot(p0, V), dot(p0, N)) / P.cell;
  let dl = vec3f(dot(rd, U), dot(rd, V), dot(rd, N)) * 0.5;
  let depth_scale = P.focal * res.y * P.cell / max(-rd.z, 0.05);
  let time = P.time;
  let flow = vec3f(0.9 * sin(time * 0.05), time * 0.22, 0.6 * sin(time * 0.037));
  let intro = G.scene_time;
  let bursts = i32(P.bursts);
  var acc = vec3f(0.0);

  for (var i = 0; i < count; i++) {
    let tt = t0 + f32(i) * step_len;
    let layer = floor(l.z);
    let lp = l + vec3f(h33(vec3f(layer, 5.3, 8.1)).xy, 0.0) - flow;
    let cell = floor(lp);
    // Most cells are empty: settle that with as few hashes as possible before the rest.
    let hc = h33(cell + 2.7);
    let cycle = time * (0.06 + 0.07 * hc.x) + hc.y;
    let slot = floor(cycle);
    let phase = cycle - slot;
    let id = cell + slot * 31.0;
    var present = h31(id + 13.7) < P.density;
    // Spectrum across the slab: bass in the middle, treble out to the sides.
    let b = slab_band(abs(cell.x + 0.5) / P.span);
    var near = 0.0;
    for (var c = 0; c < bursts; c++) {
      let k = P.burst[c];
      near = max(near, 4.2 - abs(length(cell.xy + 0.5 - k.xy) - k.z * 16.0));
    }
    if (present || b > 0.35 || near > 0.0) {
      var power = select(0.0, (1.0 + 1.6 * h31(id + 9.0)) * smoothstep(0.0, 0.2, phase) * (1.0 - smoothstep(0.7, 1.0, phase)), present);
      var color = pick(h31(id + 3.0));
      var rate = 4.0;
      if (present) {
        power *= 1.0 + 1.5 * b;
      } else if (b > 0.35 && h31(cell + 63.0) < (b - 0.35) * 0.12) {
        present = true;
        power = 1.2 * b;
        rate = 10.0;
      }
      for (var c = 0; c < bursts; c++) {
        let ring = burst_ring(P.burst[c], cell);
        if (ring < 0.03) {
          continue;
        }
        if (present) {
          power *= 1.0 + 2.5 * ring;
          color = mix(color, vec3f(1.0), 0.4 * ring);
          rate = max(rate, 16.0);
        } else if (h31(cell + f32(c) * 5.1 + 71.0) < ring * 0.5) {
          present = true;
          power = 2.0 * ring;
          color = mix(color, vec3f(1.0), 0.3);
          rate = 16.0;
        }
      }
      let appear = clamp((intro - abs(cell.x) * 0.012 - abs(cell.y) * 0.016 - hc.z * 0.7) / 0.35, 0.0, 1.0);
      if (present && power > 0.001 && appear > 0.0) {
        // Where this sample lands on the glyph's billboard; the bob moves it by at most 0.22.
        let o = (lp - cell - 0.5) / 0.8;
        let w0 = U * o.x + V * o.y + N * o.z;
        let rough = vec2f(dot(w0, right), dot(w0, up)) + 0.5;
        let bob = 0.125 * sin(time * (0.4 + 0.5 * h33(id + 1.1)) + TAU * h33(id + 4.4));
        let wb = U * bob.x + V * bob.y + N * bob.z;
        let local = rough - vec2f(dot(wb, right), dot(wb, up));
        if (all(abs(rough - 0.5) < vec2f(0.72)) && all(local > vec2f(0.0)) && all(local < vec2f(1.0))) {
          let pixels = depth_scale / tt * 0.8;
          let lod = clamp(log2(64.0 / max(pixels, 1.0)), 2.0, 6.0);
          let seed = h31(id + 11.0);
          let char_id = h31(id * 1.31 + floor(P.glyph_time * rate + seed * 9.0) * 17.17);
          let ink = glyph(char_id, local, lod);
          let cover = smoothstep(0.25, 0.45, ink) * ink;
          if (cover > 0.0) {
            let beat = floor(time * 3.5 + seed * 3.0);
            if (h31(id * 0.73 + beat * 9.13) > 1.0 - P.flicker) {
              power *= 5.5;
              color = mix(color, vec3f(1.0), 0.4);
            }
            color = mix(color, pick(fract(seed + 0.37 + time * 0.05 + lp.y * 0.012)), 0.25);
            let fog = exp(-tt / P.cell * 0.0086);
            acc += color * cover * power * appear * fog * smoothstep(1.5, 4.0, pixels);
          }
        }
      }
    }
    l += dl;
  }
  return acc * P.power;
}

// The slab, blended over last frame's trails.
@fragment
fn fs_glyphs(in: VsOut) -> @location(0) vec4f {
  let now = glyphs(in.pos.xy);
  let old = textureLoad(prev, vec2i(in.pos.xy), 0).rgb;
  return vec4f(mix(old, now, P.blend), 1.0);
}

// Soft fade toward the edges (smootherstep over `w` of the way in).
fn feather(x: f32, w: f32) -> f32 {
  if (w <= 0.0) {
    return 1.0;
  }
  let t = clamp(min(x, 1.0 - x) / w, 0.0, 1.0);
  return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn edge_mask(uv: vec2f) -> f32 {
  return feather(uv.x, P.fade * 0.34) * feather(uv.y, P.fade * 0.44);
}

// Composite: edge fade, with red and blue pulled apart more toward the edges.
@fragment
fn fs_glyphs_out(in: VsOut) -> @location(0) vec4f {
  let uv = in.uv;
  let aspect = G.res.x / G.res.y;
  let m = edge_mask(uv);
  let edge = 1.0 - m;
  let dir = (uv - 0.5) * vec2f(aspect, 1.0);
  let shift = dir * P.aberration * (0.004 + 0.05 * edge * edge) / vec2f(aspect, 1.0);
  let ur = uv + shift;
  let ub = uv - shift;
  let r = textureSampleLevel(prev, samp_clamp, ur, 0.0).r * edge_mask(ur);
  let g = textureSampleLevel(prev, samp_clamp, uv, 0.0).g * m;
  let bl = textureSampleLevel(prev, samp_clamp, ub, 0.0).b * edge_mask(ub);
  return vec4f(r, g, bl, 1.0) * G.intensity;
}
