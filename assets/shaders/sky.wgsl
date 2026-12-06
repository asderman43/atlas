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
    // x: rainbow.
    extra: vec4<f32>,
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

    // Night (sky.sun.w): stars, and the disc is the moon's.
    let night = sky.sun.w;
    if (night > 0.0 && up > 0.0) {
        // One star per lit cell of a fine grid on the direction, twinkling.
        let g = dir.xz / (up + 0.35) * 160.0;
        let cell = floor(g);
        let h = hash(cell);
        let spot = length(fract(g) - 0.5 - (vec2(hash(cell + 17.0), hash(cell + 31.0)) - 0.5) * 0.6);
        let twinkle = 0.7 + 0.3 * sin(globals.time * (1.5 + 3.0 * h) + h * 40.0);
        let star = step(0.985, h) * smoothstep(0.16, 0.05, spot) * twinkle;
        colour += vec3(0.9, 0.93, 1.0) * star * night * smoothstep(0.0, 0.15, up);
    }

    // Shooting stars: in each 6-second slot, maybe one, streaking for under
    // a second along a great circle.
    if (night > 0.0 && up > 0.0) {
        let slot = floor(globals.time / 6.0);
        let k = hash(vec2(slot, 91.0));
        let life = 0.7 + 0.4 * hash(vec2(slot, 7.0));
        let age = globals.time - slot * 6.0 - 3.0 * hash(vec2(slot, 13.0));
        if (k < 0.45 && age > 0.0 && age < life) {
            let az = 6.2832 * hash(vec2(slot, 3.0));
            let el = 0.35 + 0.5 * hash(vec2(slot, 5.0));
            let start = vec3(cos(az) * cos(el), sin(el), sin(az) * cos(el));
            // Across the sky and downward.
            let side = normalize(cross(start, vec3(0.0, 1.0, 0.0)));
            let heading = normalize(side * select(-1.0, 1.0, hash(vec2(slot, 11.0)) < 0.5) - vec3(0.0, 0.6, 0.0));
            let head = normalize(start + heading * age * 0.45);
            let tail = normalize(start + heading * max(age - 0.18, 0.0) * 0.45);
            let ab = head - tail;
            let f = clamp(dot(dir - tail, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
            let d = length(dir - (tail + ab * f));
            let fade = sin(3.1416 * age / life);
            colour += vec3(1.0, 0.97, 0.9) * smoothstep(0.003, 0.0, d) * f * fade * night * 1.4;
        }
    }

    // A rainbow (sky.extra.x) 40-42 degrees round the point opposite the
    // sun, red outside, faint violet inside.
    let bow = sky.extra.x;
    if (bow > 0.0 && up > -0.02) {
        let angle = degrees(acos(clamp(dot(dir, -sun), -1.0, 1.0)));
        let x = (angle - 40.0) / 2.4;
        if (x > 0.0 && x < 1.0) {
            let band = vec3(
                smoothstep(0.45, 0.95, x),
                smoothstep(0.15, 0.55, x) * (1.0 - smoothstep(0.65, 0.95, x)),
                1.0 - smoothstep(0.1, 0.5, x),
            );
            let edge = smoothstep(0.0, 0.15, x) * smoothstep(1.0, 0.85, x);
            colour += band * edge * bow * 0.3 * smoothstep(-0.02, 0.12, up);
        }
    }

    // Sun: a hard disc and a soft halo; the moon: a pale disc, a faint halo.
    let overcast = sky.horizon.w;
    let s = max(dot(dir, sun), 0.0) * (1.0 - 0.6 * overcast);
    let glow = mix(vec3(1.0, 0.92, 0.75) * 0.35, vec3(0.5, 0.6, 0.8) * 0.12, night);
    colour += glow * pow(s, 24.0);
    colour = mix(colour, mix(vec3(1.0, 0.98, 0.9), vec3(0.85, 0.88, 0.95), night), step(mix(0.9993, 0.9996, night), s));

    // Clouds on a plane above: projected so they shrink toward the horizon.
    if (up > 0.02) {
        let uv = dir.xz / (up + 0.12) * 1.6 + vec2(globals.time * 0.006, globals.time * 0.003);
        let c = fbm(uv);
        let cover = smoothstep(0.02, 0.2, up);
        // Posterised bands of one field: cool edges, bright cores. (Comparing
        // two fields for a lit side breaks the bands into shards.)
        // Overcast (sky.horizon.w): the cover spreads and goes grey.
        let body = smoothstep(0.545 - 0.35 * overcast, 0.56 - 0.35 * overcast, c) * cover;
        let core = smoothstep(0.615, 0.63, c) * (1.0 - overcast);
        // Clouds take the sky's light: grey-blue by night.
        // At dusk (sky.zenith.w) they glow warm.
        let lit = mix(1.0, 0.03, night);
        let dusk = sky.zenith.w;
        let edge_tone = mix(vec3(0.8, 0.86, 0.95), vec3(0.75, 0.5, 0.55), dusk * 0.7) * lit;
        let core_tone = mix(vec3(1.0, 0.99, 0.96), vec3(1.0, 0.7, 0.5), dusk * 0.7) * lit;
        let tone = mix(mix(edge_tone, core_tone, core), sky.horizon.rgb * 0.72, overcast);
        colour = mix(colour, tone, body * 0.95);
    }
    return vec4(colour, 1.0);
}
