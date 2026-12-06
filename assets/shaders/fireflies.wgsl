// Fireflies (`render/fireflies.rs`): one quad per fly, round an anchor the
// CPU put over grass near the camera; here they drift round it, blink, and
// glow (added onto the scene).

#import bevy_pbr::mesh_view_bindings::{view, globals}

const FLIES: u32 = 128u;

struct Flies {
    // x: strength (night, calm, outside, biome), y: how far they are seen.
    params: vec4<f32>,
    // xyz: anchor (world), w: the fly's own number in [0, 1), < 0: none.
    anchors: array<vec4<f32>, FLIES>,
}

@group(2) @binding(0) var<uniform> flies: Flies;

struct VertexIn {
    // x: the fly's index.
    @location(0) seed: vec3<f32>,
    @location(1) corner: vec2<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) glow: f32,
}

@vertex
fn vertex(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    let a = flies.anchors[min(u32(in.seed.x), FLIES - 1u)];
    let strength = flies.params.x;
    if (a.w < 0.0 || strength <= 0.0) {
        out.clip = vec4(0.0);
        return out;
    }
    let s = a.w;
    let t = globals.time;
    // A slow, looping drift a metre or two round the anchor.
    let wander = vec3(
        1.3 * sin(t * 0.31 + s * 40.0) + 0.5 * sin(t * 0.87 + s * 13.0),
        0.45 * sin(t * 0.53 + s * 21.0) + 0.2 * sin(t * 1.7 + s * 5.0),
        1.3 * cos(t * 0.37 + s * 33.0) + 0.5 * cos(t * 0.79 + s * 7.0),
    );
    let centre = a.xyz + wander;
    // Blinks: lit for a moment every two to four seconds.
    let period = 2.0 + 2.0 * fract(s * 7.3);
    let k = fract(t / period + s * 3.7);
    let blink = smoothstep(0.0, 0.08, k) * (1.0 - smoothstep(0.35, 0.6, k));
    let d = distance(centre, view.world_position);
    let seen = 1.0 - smoothstep(0.7 * flies.params.y, flies.params.y, d);
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    // Never under a pixel far off: a little bigger with distance.
    let half = 0.3 + d * 0.006;
    let pos = centre + (right * (in.corner.x - 0.5) + up * (in.corner.y - 0.5)) * 2.0 * half;
    out.clip = view.clip_from_world * vec4(pos, 1.0);
    out.corner = in.corner;
    out.glow = blink * seen * strength;
    return out;
}

@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    let r = length(in.corner - 0.5) * 2.0;
    // A small hot core in a wide soft halo (the quad is mostly halo).
    let core = 1.0 - smoothstep(0.05, 0.16, r);
    let halo = pow(max(1.0 - r, 0.0), 3.0) * 0.6;
    // Added (alpha 0, premultiplied): light, not paint.
    return vec4(vec3(0.75, 1.0, 0.3) * (core * 2.5 + halo) * in.glow, 0.0);
}
