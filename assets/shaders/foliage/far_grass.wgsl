// Experiment (`experiment/grass-far`): grass tufts pulled from a storage buffer
// (`src/render/foliage/far_grass.rs`). A template mesh's vertex is (u, v, tuft * 2 + quad);
// the node's `MeshTag` is where its records start: a header, then the tufts by priority.

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
}
#ifndef PREPASS_PIPELINE
#import bevy_pbr::{
    pbr_types::{pbr_input_new, STANDARD_MATERIAL_FLAGS_UNLIT_BIT, STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT},
    pbr_functions::main_pass_post_lighting_processing,
}
#endif

@group(2) @binding(0) var<storage, read> records: array<vec2<u32>>;
@group(2) @binding(1) var cards: texture_2d_array<f32>;
@group(2) @binding(2) var cards_sampler: sampler;
// x: full density; y: the far end; z: 1 to colour the rings; w unused.
@group(2) @binding(3) var<uniform> params: vec4<f32>;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
};

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) tint: vec3<f32>,
    @location(3) @interpolate(flat) layer: u32,
};

// Tufts a square unit wanted at distance `d`, over the full density (`far_grass.rs`, `wanted`).
fn wanted(d: f32) -> f32 {
    var k = 1.0;
    k = mix(k, 0.4, smoothstep(30.0, 50.0, d));
    k = mix(k, 0.1, smoothstep(85.0, 120.0, d));
    k = mix(k, 0.02, smoothstep(190.0, 240.0, d));
    return k * (1.0 - smoothstep(params.y * 0.88, params.y, d));
}

fn ramp(d: f32, a: f32, b: f32, x: f32, y: f32) -> f32 {
    return mix(x, y, smoothstep(a, b, d));
}

fn nothing() -> Out {
    var out: Out;
    out.position = vec4(0.0, 0.0, 0.0, 1.0);
    return out;
}

@vertex
fn vertex(v: Vertex) -> Out {
    let slot = mesh_functions::get_tag(v.instance_index);
    let header = records[slot];
    let code = u32(v.position.z);
    let i = code / 2u;
    let quad = code % 2u;
    if i >= header.x {
        return nothing();
    }
    let r = records[slot + 1u + i];
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let local = vec3(f32(r.x & 4095u) * 64.0 / 4095.0, f32(r.y & 65535u) * 64.0 / 65535.0, f32((r.x >> 12u) & 4095u) * 64.0 / 4095.0);
    let root = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(local, 1.0)).xyz;
    let eye = view.world_position;
    let d = distance(root, eye);
    // The node holds `header.y` of the full density; priority is within that.
    let share = f32(header.y) / 65536.0;
    let u = (f32(r.y >> 24u) + 0.5) / 256.0 * share;
    let keep = wanted(d);
    let grown = clamp((keep - u) / (0.15 * keep + 1e-5), 0.0, 1.0);
    if grown <= 0.0 {
        return nothing();
    }
    // Crossed quads near, one quad turned to the camera far; where, differs from tuft to tuft.
    let crossed = d < 36.0 + f32(i % 9u);
    if quad == 1u && !crossed {
        return nothing();
    }
    let yaw = f32((r.x >> 24u) & 15u) / 16.0 * 6.2831853;
    var across = vec3(cos(yaw + f32(quad) * 1.5708), 0.0, sin(yaw + f32(quad) * 1.5708));
    if !crossed {
        let to = root.xz - eye.xz;
        let l = max(length(to), 1e-3);
        across = vec3(-to.y / l, 0.0, to.x / l);
    }
    var width = ramp(d, 30.0, 60.0, 0.9, 1.1);
    width = ramp(d, 90.0, 130.0, width, 1.9);
    width = ramp(d, 190.0, 250.0, width, 3.5);
    var tall = ramp(d, 90.0, 130.0, 1.0, 1.25);
    tall = ramp(d, 190.0, 250.0, tall, 1.6);
    let height = f32((r.y >> 16u) & 15u) / 15.0 * 2.0 * tall;
    var world = root + across * (v.position.x - 0.5) * width * grown + vec3(0.0, (v.position.y * height) * grown - 0.04, 0.0);
    var out: Out;
    out.position = position_world_to_clip(world);
    out.world = world;
    out.uv = vec2(v.position.x, 1.0 - v.position.y);
    let kind = r.x >> 28u;
    out.layer = kind & 1u;
    let dry = f32(kind >> 1u) / 7.0;
    let t = f32((r.y >> 20u) & 15u) / 7.5 - 1.0;
    // The ground's own colour at the root, lighter toward the tip.
    let ground = vec3(81.0, 144.0, 57.0) / 255.0;
    var c = mix(ground * 0.95, ground * vec3(1.45, 1.4, 1.2), v.position.y);
    c = c * vec3(1.0 + 0.1 * t, 1.0 + 0.05 * t, 1.0 - 0.1 * t);
    c = mix(c, vec3(0.72, 0.65, 0.33) * (0.75 + 0.35 * v.position.y), 0.65 * dry);
    if params.z > 0.5 {
        c = select(select(select(vec3(0.9, 0.2, 0.2), vec3(0.2, 0.3, 0.9), d < 220.0), vec3(0.9, 0.8, 0.1), d < 100.0), vec3(0.9, 0.9, 0.9), d < 40.0);
    }
    out.tint = pow(c, vec3(2.2));
    return out;
}

#ifdef PREPASS_PIPELINE
@fragment
fn fragment(in: Out) {
    if textureSample(cards, cards_sampler, in.uv, in.layer).a < 0.5 {
        discard;
    }
}
#else
@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let texel = textureSample(cards, cards_sampler, in.uv, in.layer);
    if texel.a < 0.5 {
        discard;
    }
    // r: shade; g: a flower's head.
    var colour = in.tint * (texel.r * 1.25);
    if texel.g > 0.5 {
        colour = vec3(0.8, 0.75, 0.45);
    }
    var pbr = pbr_input_new();
    pbr.material.flags = STANDARD_MATERIAL_FLAGS_UNLIT_BIT | STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT;
    pbr.world_position = vec4(in.world, 1.0);
    pbr.frag_coord = in.position;
    pbr.is_orthographic = view.clip_from_view[3][3] == 1.0;
    return main_pass_post_lighting_processing(pbr, vec4(colour, 1.0));
}
#endif
