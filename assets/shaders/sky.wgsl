// Sky: a stylised dome that follows the camera.
//
// A three-stop gradient (horizon haze that matches the distance fog, a
// mid blue, a deep zenith), a hard-edged sun disc with a soft halo, and
// slow cumulus clouds posterised into two shades with a darker underside,
// for the toon look the terrain and water have.

#import bevy_pbr::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
}

struct SkyUniform {
    sun: vec4<f32>,
    horizon: vec4<f32>,
    zenith: vec4<f32>,
}

@group(2) @binding(0) var<uniform> sky: SkyUniform;

// Integer hash (PCG-style): `fract(sin(..))` loses precision at the large
// coordinates the cloud plane reaches near the horizon, which shows as shards.
fn hash(p: vec2<f32>) -> f32 {
    var h = bitcast<u32>(vec2<i32>(p)) * vec2(1597334673u, 3812015801u);
    var n = (h.x ^ h.y) * 1597334673u;
    n = (n ^ (n >> 16u)) * 2246822519u;
    n = n ^ (n >> 13u);
    return f32(n) * (1.0 / 4294967295.0);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 4; i++) {
        v += a * noise(q);
        q = mat2x2<f32>(0.8, 0.6, -0.6, 0.8) * q * 2.02 + 7.3;
        a *= 0.5;
    }
    return v;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(in.world_position.xyz - view.world_position);
    let sun = normalize(sky.sun.xyz);
    let up = clamp(dir.y, -1.0, 1.0);

    // Gradient: haze at the horizon, blue above, deeper at the zenith.
    let mid = mix(sky.horizon.rgb, sky.zenith.rgb, 0.55);
    var colour = mix(sky.horizon.rgb, mid, smoothstep(0.0, 0.25, up));
    colour = mix(colour, sky.zenith.rgb, smoothstep(0.25, 0.9, up));
    // Below the horizon: stay haze, so the terrain's fog meets it.
    colour = select(colour, sky.horizon.rgb, up < 0.0);

    // Sun: a hard disc and a soft halo.
    let s = max(dot(dir, sun), 0.0);
    colour += vec3(1.0, 0.92, 0.75) * 0.35 * pow(s, 24.0);
    colour = mix(colour, vec3(1.0, 0.98, 0.9), step(0.9993, s));

    // Clouds on a plane above: projected so they shrink toward the horizon.
    if (up > 0.02) {
        let uv = dir.xz / (up + 0.12) * 1.6 + vec2(globals.time * 0.006, globals.time * 0.003);
        let c = fbm(uv);
        let cover = smoothstep(0.02, 0.2, up);
        // Posterised bands of one field: cool edges, bright cores. (Comparing
        // two fields for a lit side breaks the bands into shards.)
        let body = smoothstep(0.545, 0.56, c) * cover;
        let core = smoothstep(0.615, 0.63, c);
        let edge_tone = vec3(0.8, 0.86, 0.95);
        let core_tone = vec3(1.0, 0.99, 0.96);
        colour = mix(colour, mix(edge_tone, core_tone, core), body * 0.95);
    }
    return vec4(colour, 1.0);
}
