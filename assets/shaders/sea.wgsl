// The sea beyond the window: a flat sheet at sea level, in the near water's
// look (`water.wgsl`): its colours and three-band toon light on low-poly
// facets, a glint on facets, the sky mirrored in two Fresnel steps,
// a foam band where the sea floor comes up to the surface, and fog. Depth
// under the sheet comes from the depth prepass, so the shallows near a coast
// are clear and the open sea deep blue.
//
// A river's sheet carries its flow in its UVs (world units a second): its
// facets' bobbing runs downstream.

#import bevy_pbr::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
    view_transformations::depth_ndc_to_view_z,
}
#ifdef DEPTH_PREPASS
#import bevy_pbr::prepass_utils
#endif

struct SeaUniform {
    sun: vec4<f32>,
    fog_colour: vec4<f32>,
    fog: vec4<f32>,
    // Not drawn inside this world box: the window's, whose water is
    // simulated (lake sheets). Empty for the sea, whose mesh has the hole.
    hole_min: vec4<f32>,
    hole_max: vec4<f32>,
}

@group(2) @binding(0) var<uniform> sea: SeaUniform;

// Pattern texels per world unit: the water's pixel lattice.
const PIXELS: f32 = 8.0;

fn hash(p: vec2<f32>) -> f32 {
    var h = bitcast<vec2<u32>>(vec2<i32>(p)) * vec2(1597334673u, 3812015801u);
    var n = (h.x ^ h.y) * 1597334673u;
    n = (n ^ (n >> 16u)) * 2246822519u;
    n = n ^ (n >> 13u);
    return f32(n) * (1.0 / 4294967295.0);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}


// Low-poly water: the surface shaded as a triangle lattice, FACET units
// across, whose corners bob. Each triangle takes one flat normal, so the
// light and the mirrored sky break into facets. Identical in `water.wgsl`
// and `sea.wgsl`: the two meet at the window's edge.
const FACET: f32 = 3.5;
// How far a corner rides up and down.
const FACET_AMP: f32 = 0.45;

// A lattice corner's height (`c` its lattice index, `w` its world xz): two
// slow swells crossing, so facets line up in rows of waves, and a little of
// its own; on flowing water (`flow`, units a second) the swell runs
// downstream.
fn corner_height(c: vec2<f32>, w: vec2<f32>, time: f32, flow: vec2<f32>) -> f32 {
    let speed = length(flow);
    let down = select(vec2(0.8, 0.6), flow / max(speed, 1e-4), speed > 0.01);
    let swell = sin(dot(w, down) * 0.45 - time * (1.1 + speed * 0.45));
    let cross = sin(dot(w, vec2(-0.5, 0.87)) * 0.7 - time * 0.8);
    let own = sin(time * (0.9 + 0.5 * hash(c + vec2(57.0, 11.0))) + hash(c) * 6.2831);
    return FACET_AMP * (0.55 * swell + 0.3 * cross + 0.35 * own);
}

// The facet normal at world `xz` (simplex lattice: skew, pick the cell's
// triangle, unskew its corners).
fn facet_normal(xz: vec2<f32>, time: f32, flow: vec2<f32>) -> vec3<f32> {
    let F2 = 0.36602540378;
    let G2 = 0.21132486540;
    let p = xz / FACET;
    let i = floor(p + (p.x + p.y) * F2);
    let x0 = p - (i - (i.x + i.y) * G2);
    let o = select(vec2(0.0, 1.0), vec2(1.0, 0.0), x0.x > x0.y);
    let ca = i;
    let cb = i + o;
    let cc = i + vec2(1.0);
    let wa = (ca - (ca.x + ca.y) * G2) * FACET;
    let wb = (cb - (cb.x + cb.y) * G2) * FACET;
    let wc = (cc - (cc.x + cc.y) * G2) * FACET;
    let a = vec3(wa.x, corner_height(ca, wa, time, flow), wa.y);
    let b = vec3(wb.x, corner_height(cb, wb, time, flow), wb.y);
    let c = vec3(wc.x, corner_height(cc, wc, time, flow), wc.y);
    let n = normalize(cross(b - a, c - a));
    return select(n, -n, n.y < 0.0);
}

// 1 where facets span plenty of pixels (`t` away, seen along `dir`),
// fading to 0 (flat water) before they shrink to a few and shimmer.
fn facet_fade(t: f32, dir: vec3<f32>) -> f32 {
    let on_surface = pixel_size(t) / max(abs(dir.y), 0.05);
    return 1.0 - smoothstep(FACET / 24.0, FACET / 8.0, on_surface);
}

// How a facet's tilt shades it, on top of the toon bands: lit faces a
// little brighter, faces turned away a little darker.
// The tilt alone can't keep facets apart: two triangles sharing an edge
// that runs toward the sun share their slope that way, so they light
// alike and merge into a rhombus (a trapezoid in perspective). Each
// triangle also gets its own slowly breathing tint (`facet_tint`).
fn facet_shade(n: vec3<f32>, sun: vec3<f32>, tint: f32) -> f32 {
    return clamp(1.0 + 0.9 * (dot(n, sun) - sun.y), 0.75, 1.25) * (1.0 + 0.14 * tint);
}

// A triangle of the facet lattice's own tint in [-1, 1], at world `xz`.
fn facet_tint(xz: vec2<f32>, time: f32) -> f32 {
    let p = xz / FACET;
    let i = floor(p + (p.x + p.y) * 0.36602540378);
    let x0 = p - (i - (i.x + i.y) * 0.21132486540);
    let id = i * 2.0 + select(vec2(0.0), vec2(1.0, 0.0), x0.x > x0.y);
    return sin(time * (0.4 + 0.3 * hash(id + vec2(13.0, 71.0))) + hash(id) * 6.2831);
}


fn pixel_size(t: f32) -> f32 {
    return 2.0 * t / (view.clip_from_view[1][1] * view.viewport.w);
}

// The sky dome's gradient, as `water.wgsl` has it.
fn sky(d: vec3<f32>) -> vec3<f32> {
    let zenith = vec3(0.047, 0.188, 0.716);
    let horizon = sea.fog_colour.rgb;
    let mid = mix(horizon, zenith, 0.55);
    let up = max(d.y, 0.0);
    return mix(mix(horizon, mid, smoothstep(0.0, 0.25, up)), zenith, smoothstep(0.25, 0.9, up));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let time = globals.time;
    let p = in.world_position.xyz;
    if (all(p > sea.hole_min.xyz) && all(p < sea.hole_max.xyz)) {
        discard;
    }
    let to = p - view.world_position;
    let t = length(to);
    let dir = to / t;
    let sun = normalize(sea.sun.xyz);

    // Vertical depth of the sea floor under this point, from the prepass.
    var depth = 100.0;
#ifdef DEPTH_PREPASS
    let scene = prepass_utils::prepass_depth(in.position, 0u);
    if (scene > 0.0) {
        let forward = normalize(-view.world_from_view[2].xyz);
        let floor_t = -depth_ndc_to_view_z(scene) / max(dot(dir, forward), 1e-4);
        depth = max(floor_t - t, 0.0) * max(-dir.y, 0.05);
    }
#endif

    let q = floor(p * PIXELS) / PIXELS;

    var flow = vec2(0.0);
#ifdef VERTEX_UVS_A
    flow = in.uv;
#endif
    // Facets, as on the near water; on a river their bobbing runs
    // downstream.
    let facets = facet_fade(t, dir);
    let n = normalize(mix(vec3(0.0, 1.0, 0.0), facet_normal(p.xz, time, flow), facets));

    let lambert = max(sun.y, 0.0);
    let band = 0.62 + 0.2 * smoothstep(0.2, 0.26, lambert) + 0.18 * smoothstep(0.62, 0.68, lambert);
    let shallow = vec3(0.20, 0.62, 0.70);
    let deep = vec3(0.05, 0.27, 0.48);
    // The near water's ramp exactly (`water.wgsl`): the two must meet
    // without a seam at the window's edge.
    let depthy = smoothstep(0.3, 4.0, depth);
    var colour = mix(shallow, deep, depthy) * band * mix(1.0, facet_shade(n, sun, facet_tint(p.xz, time)), facets);
    var alpha = mix(0.55, 0.85, depthy) * mix(0.3, 1.0, smoothstep(0.05, 0.35, depth));

    let glint = step(0.985, max(dot(reflect(dir, n), sun), 0.0)) * facets;
    colour += vec3(0.6) * glint;

    let fresnel = pow(1.0 - max(-dir.y, 0.0), 5.0);
    let mirror = 0.1 + 0.25 * smoothstep(0.18, 0.22, fresnel) + 0.25 * smoothstep(0.5, 0.54, fresnel);
    colour = mix(colour, sky(reflect(dir, normalize(mix(vec3(0.0, 1.0, 0.0), n, 0.6)))), mirror);
    alpha = max(alpha, mirror);

    let edge = 0.3 + 0.1 * noise(q.xz * 1.7 + time * 0.6);
    let soft = clamp(pixel_size(t) * 0.5, 0.005, 0.06);
    let foam = smoothstep(-soft, soft, edge - depth) * smoothstep(-soft, soft, depth - (edge - 0.12));
    colour = mix(colour, vec3(0.93, 0.97, 1.0), foam);
    alpha = max(alpha, 0.9 * foam);

    let fog = clamp((t - sea.fog.x) / (sea.fog.y - sea.fog.x), 0.0, 1.0);
    return vec4(mix(colour, sea.fog_colour.rgb, fog), mix(alpha, 1.0, fog));
}
