// The water film (`water/render.rs`): Bevy's PBR lighting over a surface
// shaded here.
//
// - Ripples: value noise in world space carried along the flow (UV 0 its
//   x, z; UV 1 x its y) by a flow map, stretched down falls, as a normal:
//   its gradient taken into the surface's plane. World space, so it runs
//   on across triangles whatever their faces.
// - The sky by fresnel (`sky`, the fog colour, so it follows the day), and
//   the sun's glint from the lighting (low roughness).
// - Foam: streaks down falls, flecks where the water runs, white and rough.
// - Opacity: thin film is clear looked into, opaque at grazing angles and
//   in foam; the film's own alpha (vertex colour a) fades its dry edges.
//
// Vertex colour: r falling, g moving, a the film's alpha.

#import bevy_pbr::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{globals, view},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
}

@group(2) @binding(100) var<uniform> colour: vec4<f32>;
@group(2) @binding(101) var<uniform> sky: vec4<f32>;

fn ihash(v: u32) -> u32 {
    var n = v * 747796405u + 2891336453u;
    n = ((n >> ((n >> 28u) + 4u)) ^ n) * 277803737u;
    return (n >> 22u) ^ n;
}

fn hash3(p: vec3<i32>) -> f32 {
    let h = ihash(bitcast<u32>(p.x) ^ ihash(bitcast<u32>(p.y) ^ ihash(bitcast<u32>(p.z))));
    return f32(h) / 4294967295.0;
}

// Value noise, 0 to 1, smooth.
fn noise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let x00 = mix(hash3(i), hash3(i + vec3(1, 0, 0)), u.x);
    let x10 = mix(hash3(i + vec3(0, 1, 0)), hash3(i + vec3(1, 1, 0)), u.x);
    let x01 = mix(hash3(i + vec3(0, 0, 1)), hash3(i + vec3(1, 0, 1)), u.x);
    let x11 = mix(hash3(i + vec3(0, 1, 1)), hash3(i + vec3(1, 1, 1)), u.x);
    return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

// A rotation off the axes: flow along an axis (falls run straight down)
// would line the noise's lattice up with it and show it.
const SKEW: mat3x3<f32> = mat3x3<f32>(
    vec3(0.788, 0.375, -0.488),
    vec3(-0.212, 0.904, 0.371),
    vec3(0.578, -0.205, 0.790),
);

// Falls' features are this much longer down the fall than across it.
const FALL_SCALE: vec3<f32> = vec3(1.0, 0.22, 1.0);

// Ripple height of one layer set at `q`.
fn layers(q: vec3<f32>) -> f32 {
    let r = SKEW * q;
    return noise(r * 1.6) * 0.45 + noise(r * 3.1 + vec3(5.2, 1.3, 7.7)) * 0.12 + noise(r * 0.7 + vec3(2.1, 9.4, 3.3)) * 0.6;
}

// A flow map: the pattern carried along `f` at `speed` for a cycle, two
// cycles half a cycle apart crossfaded, so however the flow turns over the
// surface the pattern is never carried further than a cycle's run (carried
// for ever, it would shear apart where the flow turns). `scale` stretches
// it (falls), `drift` boils still water through time.
fn carried(p: vec3<f32>, f: vec3<f32>, speed: f32, time: f32, scale: vec3<f32>, drift: f32) -> f32 {
    let a = fract(time);
    let b = fract(time + 0.5);
    let wa = 1.0 - abs(1.0 - 2.0 * a);
    let boil = vec3(0.0, drift * time * 0.3, 0.0);
    let ha = layers((p - f * (a * speed)) * scale + boil);
    let hb = layers((p - f * (b * speed)) * scale + vec3(0.37, 0.71, 0.13) + boil);
    return mix(hb, ha, wa);
}

// The ripple height at `p`: the falls' stretched pattern blended with the
// film's by `fall`, each worked out only where it shows.
fn ripples(p: vec3<f32>, f: vec3<f32>, speed: f32, fall: f32, time: f32, drift: f32) -> f32 {
    var h = 0.0;
    if fall < 0.99 {
        h += carried(p, f, speed, time, vec3(1.0), drift) * (1.0 - fall);
    }
    if fall > 0.01 {
        h += carried(p, vec3(0.0, -1.0, 0.0), speed * 2.5, time, FALL_SCALE, 0.0) * fall;
    }
    return h;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let fall = in.color.r;
    let moving = in.color.g;
    let film = in.color.a;
    let raw = vec3(in.uv.x, in.uv_b.x, in.uv.y);
    let f = select(vec3(0.0), normalize(raw), dot(raw, raw) > 0.01);
    // Cycles of the flow map, and the run per cycle downstream.
    let time = globals.time * sky.w * 0.6;
    let speed = 1.6 * moving;
    let drift = 1.0 - moving;
    let p = in.world_position.xyz;

    var n = normalize(in.world_normal);
    if !is_front {
        n = -n;
    }
    // The ripples' gradient, in the surface's plane.
    let e = 0.04;
    let h0 = ripples(p, f, speed, fall, time, drift);
    let g = vec3(
        ripples(p + vec3(e, 0.0, 0.0), f, speed, fall, time, drift) - h0,
        ripples(p + vec3(0.0, e, 0.0), f, speed, fall, time, drift) - h0,
        ripples(p + vec3(0.0, 0.0, e), f, speed, fall, time, drift) - h0,
    ) / e;
    let flat_g = g - n * dot(g, n);
    let strength = mix(0.07, 0.16, max(moving, fall));
    let rippled = normalize(n - flat_g * strength);

    // Foam: long streaks down falls, flecks where it runs (the same flow
    // map, coarser).
    var foam = 0.0;
    if fall > 0.01 {
        let streak = carried(p * vec3(2.2, 1.0, 2.2), vec3(0.0, -1.0, 0.0), 4.0, time * 1.3, FALL_SCALE, 0.0);
        foam += (0.25 + 0.75 * smoothstep(0.5, 0.8, streak)) * fall;
    }
    if moving > 0.01 && fall < 0.99 {
        let fleck = carried(p * 1.7 + vec3(3.0, 0.0, 1.0), f, speed * 1.7, time, vec3(1.0), 0.0);
        foam += smoothstep(0.82, 1.0, fleck) * moving * (1.0 - fall) * 0.6;
    }
    foam = clamp(foam, 0.0, 1.0);

    let v = normalize(view.world_position - p);
    let facing = clamp(dot(rippled, v), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - facing, 5.0);

    pbr_input.N = rippled;
    pbr_input.world_normal = rippled;
    pbr_input.material.base_color = vec4(mix(colour.rgb, vec3(0.92, 0.97, 1.0), foam), 1.0);
    pbr_input.material.perceptual_roughness = mix(0.06, 0.65, foam);
    let lit = apply_pbr_lighting(pbr_input);
    // The sky, where the water isn't foam.
    let reflected = mix(lit.rgb, sky.rgb, fresnel * (1.0 - foam) * 0.9);
    let alpha = film * clamp(colour.a + fresnel * 0.4 + foam * 0.55 + fall * 0.25, 0.0, 0.96);
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, vec4(reflected, alpha));
    return out;
}
