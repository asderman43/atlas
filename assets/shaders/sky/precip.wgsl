// Rain and snow (`render/weather.rs`): quads seeded in a unit cube, falling
// with time and wrapped into a box round the camera. Rain is a thin
// vertical streak turned to face the camera; snow a round flake that sways.

#import bevy_pbr::mesh_view_bindings::{view, globals}

struct Precip {
    // x: share of drops drawn, y: snow, z: box size, w: light.
    params: vec4<f32>,
}

@group(2) @binding(0) var<uniform> precip: Precip;

struct VertexIn {
    @location(0) seed: vec3<f32>,
    @location(1) corner: vec2<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) fade: f32,
}

@vertex
fn vertex(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    let size = precip.params.z;
    let snow = precip.params.y;
    let t = globals.time;
    // Each drop is kept or not by its own number against the share drawn.
    let pick = fract(in.seed.x * 13.7 + in.seed.y * 3.1 + in.seed.z * 7.9);
    if (pick >= precip.params.x) {
        out.clip = vec4(0.0);
        return out;
    }
    let speed = mix(17.0, 1.7, snow) * (0.85 + 0.3 * fract(in.seed.z * 31.0));
    var p = in.seed * size;
    p.y -= t * speed;
    // Snow drifts and sways; rain leans a little with the wind.
    p.x += snow * (0.7 * sin(t * 0.9 + in.seed.z * 40.0) + 0.6 * t) + (1.0 - snow) * 1.5 * t;
    p.z += snow * 0.7 * cos(t * 0.7 + in.seed.x * 40.0);
    let cam = view.world_position;
    let rel = p - cam;
    let w = rel - size * floor(rel / size) - 0.5 * size;
    let centre = cam + w;
    var right: vec3<f32>;
    var up: vec3<f32>;
    var half: vec2<f32>;
    if (snow > 0.5) {
        right = view.world_from_view[0].xyz;
        up = view.world_from_view[1].xyz;
        half = vec2(0.055, 0.055);
    } else {
        let to_cam = vec3(cam.x - centre.x, 0.0, cam.z - centre.z);
        right = normalize(cross(vec3(0.0, 1.0, 0.0), to_cam + vec3(1e-4, 0.0, 0.0)));
        up = normalize(vec3(-0.08, 1.0, 0.0));
        half = vec2(0.012, 0.32);
    }
    let pos = centre + right * (in.corner.x - 0.5) * 2.0 * half.x + up * (in.corner.y - 0.5) * 2.0 * half.y;
    out.clip = view.clip_from_world * vec4(pos, 1.0);
    out.corner = in.corner;
    // Thin out toward the box's edge (no wall of drops) and right at the eye.
    let d = length(w);
    out.fade = (1.0 - smoothstep(0.3 * size, 0.5 * size, d)) * smoothstep(2.0, 5.0, d);
    return out;
}

@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    let snow = precip.params.y;
    let light = precip.params.w;
    var a: f32;
    var colour: vec3<f32>;
    if (snow > 0.5) {
        let r = length(in.corner - 0.5) * 2.0;
        a = smoothstep(1.0, 0.5, r) * 0.9;
        colour = vec3(0.95, 0.97, 1.0) * light;
    } else {
        a = 0.35 * smoothstep(0.0, 0.3, in.corner.y);
        colour = vec3(0.65, 0.72, 0.85) * light;
    }
    return vec4(colour, a * in.fade);
}
