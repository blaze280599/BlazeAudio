// Scene: "Neon Tunnel" — a flight down a winding tunnel (round, hexagonal, square or triangular)
// lined with rings of light. Each ring is a dashed spectrum wrapped around the walls, bass along
// the floor and treble across the roof, mirrored left and right; rails run along the corners,
// sparks streak past on the walls, and a light burns at the far end.
//
// Audio: energy and beats speed the flight (in tunnel.rs); every beat fires a bright pulse ring
// that races off down the tunnel and makes the far light flare; highs and hats light the sparks.
// The intro builds the tunnel from the far end toward the camera.

struct Params {
  sides: f32, travel: f32, spin: f32, twist: f32,
  bend: f32, _pad0: f32, _pad1: f32, _pad2: f32,
};

@group(0) @binding(3) var<uniform> P: Params;

// Distance after which everything repeats (tunnel.rs wraps `travel` here).
const WRAP: f32 = 640.0;
// Rings every RING_GAP tunnel radii (640 per wrap).
const RING_GAP: f32 = 1.0;
const DASHES: f32 = 48.0;
const Z_MAX: f32 = 40.0;

// Centre line of the tunnel at distance w; every frequency is a whole number of turns per WRAP.
fn path(w: f32) -> vec2f {
  let f = TAU / WRAP;
  let a = vec2f(sin(w * f * 7.0) + 0.45 * sin(w * f * 3.0 + 1.3), 0.8 * cos(w * f * 5.0) + 0.35 * sin(w * f * 11.0));
  return a * P.bend * 2.2;
}

// Where the tunnel's centre at depth z appears on screen, relative to the middle. The camera
// looks along the tunnel, so its own heading is taken out.
fn offset(z: f32) -> vec2f {
  let here = path(P.travel);
  let heading = (path(P.travel + 0.5) - here) * 2.0;
  return (path(P.travel + z) - here - heading * z) / z;
}

// Wall radius at angle a: 1 for a circle, the polygon's edge otherwise (inradius 1).
fn boundary(a: f32) -> f32 {
  if (P.sides < 2.5) { return 1.0; }
  let seg = TAU / P.sides;
  let m = a - seg * floor(a / seg) - seg * 0.5;
  return 1.0 / cos(m);
}

// Wraps x into [0, n).
fn wrapn(x: f32, n: f32) -> f32 {
  return x - n * floor(x / n);
}

// Antialiased line on whole numbers of `v`, `w` pixels wide, given its screen derivative `fw`.
fn line_at(v: f32, fw: f32, w: f32) -> f32 {
  let d = abs(fract(v + 0.5) - 0.5) / max(fw, 1e-4);
  return 1.0 - smoothstep(w * 0.5, w * 0.5 + 1.0, d);
}

@fragment
fn fs_tunnel(in: VsOut) -> @location(0) vec4f {
  // Screen height spans -1..1, y up.
  let p = (in.pos.xy - G.res * 0.5) * G.inv_res.y * vec2f(2.0, -2.0);
  let px = max(1.0, G.res.y / 1080.0);

  // Find the wall point behind this pixel: guess the depth, take the bend into account, repeat.
  var q = p;
  var z = 1.0;
  var aw = 0.0;
  for (var i = 0; i < 3; i++) {
    let a = atan2(q.y, q.x);
    aw = a + P.spin + z * P.twist * 0.06;
    z = clamp(boundary(aw) / max(length(q), 1e-3), 0.05, Z_MAX * 1.5);
    q = p - offset(z);
  }
  let w = z + P.travel;
  let u = aw / TAU;

  // Derivatives: around the tunnel, take the smaller of two seams so atan2's jump doesn't show.
  let fu = min(fwidth(u), fwidth(fract(u + 0.5)));
  let fz = fwidth(w);

  // Spectrum by screen angle: bass along the floor, treble across the roof.
  let up = atan2(q.x, -q.y);
  let bx = abs(up) / PI;
  let lvl = band(bx) * min(G.intensity, 1.5);

  // Rings, dashed around the tunnel, thinning out as they crowd together in the distance.
  let rc = w / RING_GAP;
  let crowd = 1.0 - smoothstep(0.12, 0.4, fz / RING_GAP);
  let ring = line_at(rc, fz / RING_GAP, px * mix(1.0, 2.6, exp(-z * 0.35))) * crowd;
  let g = abs(fract(u * DASHES) - 0.5);
  let dash = mix(1.0, 1.0 - smoothstep(0.36, 0.44, g), 1.0 - smoothstep(0.08, 0.3, fu * DASHES));
  let rid = wrapn(floor(rc + 0.5), WRAP / RING_GAP);
  let shimmer = 0.85 + 0.3 * hash11(rid * 7.1 + floor(G.time * 12.0)) * G.hat;
  var rcol = mix(pal(0), pal(1), smoothstep(0.1, 0.8, lvl));
  rcol = mix(rcol, vec3f(1.0), smoothstep(0.7, 1.2, lvl) * 0.4);
  var col = rcol * ring * dash * (0.22 + lvl * 2.6) * shimmer * 1.5;
  // Each ring lights the wall around it a little.
  let near_ring = abs(fract(rc + 0.5) - 0.5) * RING_GAP;
  col += rcol * exp(-near_ring * 5.0) * (0.03 + lvl * 0.12) * crowd;

  // Rails along the corners (eight on a round tunnel), and a faint panel grid.
  let rails = select(P.sides, 8.0, P.sides < 2.5);
  let rail = line_at(u * rails, fu * rails, px * 1.4) * (1.0 - smoothstep(0.1, 0.35, fu * rails));
  col += mix(pal(0), pal(2), 0.5) * rail * (0.35 + 0.25 * G.energy);
  let panel = line_at(u * DASHES * 0.5, fu * DASHES * 0.5, px) * (1.0 - smoothstep(0.05, 0.25, fu * DASHES * 0.5));
  col += pal(0) * panel * 0.07;
  col += pal(3) * 0.012 + pal(0) * 0.02;

  // Sparks: short streaks on the walls, lit by the highs.
  let sc = vec2f(u * 64.0, w * 2.0);
  let cell = floor(sc);
  let hid = vec2f(wrapn(cell.x, 64.0), wrapn(cell.y, WRAP * 2.0));
  let h = hash21(hid);
  if (h > 0.9) {
    let o = vec2f(hash21(hid + 3.7), hash21(hid + 9.1)) * 0.6 + 0.2;
    let d = (fract(sc) - o) * vec2f(5.0, 1.4);
    let blink = step(0.35, hash11(h * 91.0 + floor(G.time * 6.0 + h * 9.0)));
    let lit = 0.15 + G.treble * 1.6 + G.hat * 2.2 * G.intensity;
    col += mix(pal(1), vec3f(1.0), 0.5) * exp(-dot(d, d) * 4.0) * blink * lit * crowd;
  }

  // Beat pulse: a ring of light shot down the tunnel.
  let age = G.beat_age;
  let zb = 0.6 + age * 24.0;
  let env = (1.0 - smoothstep(0.0, 1.4, age)) * min(G.intensity, 1.5);
  let pd = (z - zb) / (0.25 + zb * 0.05);
  let pulse = exp(-pd * pd) * env;
  col += mix(pal(2), vec3f(1.0), 0.35) * pulse * 2.6;

  // Distance: fog toward a haze.
  let fog = exp(-z * 0.085);
  let haze = mix(pal(0), pal(1), 0.5) * (0.05 + 0.05 * G.energy);
  col = mix(haze, col, fog);

  // Intro: the tunnel builds from the far end toward the camera, with a bright seam at the front.
  let intro = smoothstep(0.0, 1.2, G.scene_time);
  let edge = 1.0 + (Z_MAX - 1.0) * pow(1.0 - intro, 3.0);
  col *= smoothstep(edge - 0.5, edge + 0.5, z);
  let ed = (z - edge) / 0.3;
  col += rcol * exp(-ed * ed) * (1.0 - intro) * 2.0;

  // The light at the end, there from the start.
  let l = length(p - offset(Z_MAX));
  let flare = 1.0 + 1.5 * G.kick * G.intensity;
  col += mix(pal(1), pal(2), 0.3) * exp(-l * 3.5) * (0.25 + 0.5 * G.energy) * flare;
  col += mix(pal(1), vec3f(1.0), 0.6) * exp(-l * l * 600.0) * 1.2 * flare;
  return vec4f(col, 1.0);
}
