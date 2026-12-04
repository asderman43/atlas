// The sea beyond the window: a flat sheet at sea level, in the near water's
// look (`water.wgsl`): its colours and three-band toon light, wave lines on
// the pixel lattice, a sparse glint, the sky mirrored in two Fresnel steps,
// a foam band where the sea floor comes up to the surface, and fog. Depth
// under the sheet comes from the depth prepass, so the shallows near a coast
// are clear and the open sea deep blue.
//
// A river's sheet carries its flow in its UVs (world units a second): its
// ripples and wave lines move downstream, two phases of a flow map blended
// so the pattern never stretches far where the river bends.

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

// The ripple normal's offsets (xy) and the wave lines (z) at `p`.
fn waves(p: vec3<f32>, time: f32, fine: f32) -> vec3<f32> {
    let q = floor(p * PIXELS) / PIXELS;
    let r = vec2(
        noise(p.xz * 1.3 + vec2(time * 0.6, 0.0)) - 0.5,
        noise(p.xz * 1.3 + vec2(0.0, time * 0.5) + 31.0) - 0.5,
    );
    let w1 = noise(q.xz * 0.32 + vec2(time * 0.12, time * 0.07));
    let w2 = noise(q.xz * 0.45 - vec2(time * 0.09, -time * 0.11) + 17.0);
    let line = step(0.93, 1.0 - abs(w1 - w2) * 4.0) * step(0.45, noise(q.xz * 0.15 + 5.0)) * fine;
    return vec3(r, line);
}

// Seconds over which a flow phase moves before it fades out and restarts.
const FLOW_PERIOD: f32 = 3.0;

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

    // Patterns fade out before their texels shrink to a pixel.
    let on_surface = pixel_size(t) / max(abs(dir.y), 0.05);
    let fine = 1.0 - smoothstep(0.6 / PIXELS, 1.2 / PIXELS, on_surface);
    let q = floor(p * PIXELS) / PIXELS;

    var flow = vec2(0.0);
#ifdef VERTEX_UVS_A
    flow = in.uv;
#endif
    var wave: vec3<f32>;
    if (any(flow != vec2(0.0))) {
        // Two phases half a period apart, each weighted to zero as it
        // jumps back.
        let ph = fract(time / FLOW_PERIOD + vec2(0.0, 0.5));
        let a = waves(p - vec3(flow.x, 0.0, flow.y) * ph.x * FLOW_PERIOD, time, fine);
        let b = waves(p - vec3(flow.x, 0.0, flow.y) * ph.y * FLOW_PERIOD + 23.0, time, fine);
        let k = abs(1.0 - 2.0 * ph.x);
        wave = mix(a, b, k);
        wave.z = max(a.z * (1.0 - k), b.z * k) * 1.4;
    } else {
        wave = waves(p, time, fine);
    }
    let r = wave.xy;
    let n = normalize(vec3(0.0, 1.0, 0.0) + vec3(r.x, 0.0, r.y) * 0.35 * fine);

    let lambert = max(dot(n, sun), 0.0);
    let band = 0.62 + 0.2 * smoothstep(0.2, 0.26, lambert) + 0.18 * smoothstep(0.62, 0.68, lambert);
    let shallow = vec3(0.20, 0.62, 0.70);
    let deep = vec3(0.05, 0.27, 0.48);
    // The near water's ramp exactly (`water.wgsl`): the two must meet
    // without a seam at the window's edge.
    let depthy = smoothstep(0.3, 4.0, depth);
    var colour = mix(shallow, deep, depthy) * band;
    var alpha = mix(0.55, 0.85, depthy) * mix(0.3, 1.0, smoothstep(0.05, 0.35, depth));

    let line = min(wave.z, 1.0);
    colour = mix(colour, vec3(0.62, 0.88, 0.95), line * 0.7);
    alpha = max(alpha, line * 0.8);

    let crest = step(0.7, noise(q.xz * 2.3 + vec2(time * 0.8, -time * 0.5)));
    let glint = step(0.993, max(dot(reflect(dir, n), sun), 0.0)) * crest * fine;
    colour += vec3(0.8) * glint;

    let fresnel = pow(1.0 - max(-dir.y, 0.0), 5.0);
    let mirror = 0.1 + 0.25 * smoothstep(0.18, 0.22, fresnel) + 0.25 * smoothstep(0.5, 0.54, fresnel);
    colour = mix(colour, sky(reflect(dir, normalize(mix(vec3(0.0, 1.0, 0.0), n, 0.25)))), mirror);
    alpha = max(alpha, mirror);

    let edge = 0.3 + 0.1 * noise(q.xz * 1.7 + time * 0.6);
    let soft = clamp(pixel_size(t) * 0.5, 0.005, 0.06);
    let foam = smoothstep(-soft, soft, edge - depth) * smoothstep(-soft, soft, depth - (edge - 0.12));
    colour = mix(colour, vec3(0.93, 0.97, 1.0), foam);
    alpha = max(alpha, 0.9 * foam);

    let fog = clamp((t - sea.fog.x) / (sea.fog.y - sea.fog.x), 0.0, 1.0);
    return vec4(mix(colour, sea.fog_colour.rgb, fog), mix(alpha, 1.0, fog));
}
