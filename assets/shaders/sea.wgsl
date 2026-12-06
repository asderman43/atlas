// The sea beyond the window: a flat sheet at sea level, in the near water's
// look (`water.wgsl`): its colours and three-band toon light on slow
// swells, a glint on them, the sky mirrored in two Fresnel steps,
// a foam band where the sea floor comes up to the surface, and fog. Depth
// under the sheet comes from the depth prepass, so the shallows near a coast
// are clear and the open sea deep blue.
//
// A river's sheet carries its flow in its UVs (world units a second): its
// swell runs downstream.

#import bevy_pbr::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals, clusterable_objects},
    clustered_forward,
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


// Swells: two slow waves crossing tilt the normal of still water and the
// sea (shading only: the surface stays flat). Smooth, with no lattice, so
// no triangles or tiles show. Identical in `water.wgsl` and `sea.wgsl`:
// the two meet at the window's edge. On flowing water (`flow`, units a
// second) the main swell runs downstream.
const SWELL_AMP: f32 = 0.45;

fn swell_normal(xz: vec2<f32>, time: f32, flow: vec2<f32>) -> vec3<f32> {
    let speed = length(flow);
    let down = select(vec2(0.8, 0.6), flow / max(speed, 1e-4), speed > 0.01);
    let side = vec2(-0.5, 0.87);
    let a = cos(dot(xz, down) * 0.45 - time * (1.1 + speed * 0.45)) * 0.55 * 0.45;
    let b = cos(dot(xz, side) * 0.7 - time * 0.8) * 0.3 * 0.7;
    let g = SWELL_AMP * (a * down + b * side);
    return normalize(vec3(-g.x, 1.0, -g.y));
}

// 1 where the swells span plenty of pixels (`t` away, seen along `dir`),
// fading to 0 (flat water) before they shrink to a few and shimmer.
fn swell_fade(t: f32, dir: vec3<f32>) -> f32 {
    let on_surface = pixel_size(t) / max(abs(dir.y), 0.05);
    return 1.0 - smoothstep(0.15, 0.45, on_surface);
}

// How a swell's tilt shades it, on top of the toon bands: slopes facing the
// sun a little brighter, slopes turned away a little darker.
fn swell_shade(n: vec3<f32>, sun: vec3<f32>) -> f32 {
    return clamp(1.0 + 0.9 * (dot(n, sun) - sun.y), 0.75, 1.25);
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

const PLAIN_WATER: bool = true;
const PLAIN_BLUE: vec3<f32> = vec3(0.05, 0.25, 0.6);

// Torches and the lantern on the plain water: the point lights of the
// pixel's cluster, Lambert on a level surface, in the units the plain colour
// is in (exposed like the PBR terrain). Same in `water.wgsl` and `sea.wgsl`.
fn point_glow(frag: vec2<f32>, p: vec3<f32>) -> vec3<f32> {
    let view_z = (view.view_from_world * vec4(p, 1.0)).z;
    let ranges = clustered_forward::unpack_clusterable_object_index_ranges(
        clustered_forward::fragment_cluster_index(frag, view_z, false));
    var sum = vec3(0.0);
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_spot_light_index_offset; i++) {
        let light = &clusterable_objects.data[clustered_forward::get_clusterable_object_id(i)];
        let d = (*light).position_radius.xyz - p;
        let d2 = dot(d, d);
        let f = d2 * (*light).color_inverse_square_range.w;
        let fade = clamp(1.0 - f * f, 0.0, 1.0);
        let up = clamp(d.y * inverseSqrt(max(d2, 1e-4)), 0.0, 1.0);
        sum += (*light).color_inverse_square_range.rgb * fade * fade / max(d2, 1e-4) * up;
    }
    return sum * view.exposure / 3.14159265;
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
    // Plain water, as `water.wgsl`'s `PLAIN_WATER`: one flat blue, fogged.
    if (PLAIN_WATER) {
        let f = clamp((t - sea.fog.x) / (sea.fog.y - sea.fog.x), 0.0, 1.0);
        return vec4(mix(PLAIN_BLUE * (sea.sun.w + point_glow(in.position.xy, p)), sea.fog_colour.rgb, f), 1.0);
    }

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
    let swells = swell_fade(t, dir);
    let n = normalize(mix(vec3(0.0, 1.0, 0.0), swell_normal(p.xz, time, flow), swells));

    let lambert = max(sun.y, 0.0);
    let band = 0.62 + 0.2 * smoothstep(0.2, 0.26, lambert) + 0.18 * smoothstep(0.62, 0.68, lambert);
    let shallow = vec3(0.20, 0.62, 0.70);
    let deep = vec3(0.05, 0.27, 0.48);
    // The near water's ramp exactly (`water.wgsl`): the two must meet
    // without a seam at the window's edge.
    let depthy = smoothstep(0.3, 4.0, depth);
    var colour = mix(shallow, deep, depthy) * band * mix(1.0, swell_shade(n, sun), swells);
    var alpha = mix(0.55, 0.85, depthy) * mix(0.3, 1.0, smoothstep(0.05, 0.35, depth));

    let glint = step(0.985, max(dot(reflect(dir, n), sun), 0.0)) * swells;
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
