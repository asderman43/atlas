// Far trees as cards (`render/impostors.rs`, `docs/design/far-trees.md`): each
// card turns toward the camera about its upright axis, shows the two
// atlas views nearest the camera's azimuth round the tree, blended, and is
// lit from the baked normals as the tree meshes are, with the one light its
// tree has (`daylight.wesl`; Bevy's PBR with `--experiment lit` only).
//
// The level-change crossfade is the trees' (`trees.wesl`): a node's
// `MeshTag` says when it began, the two sides dither on complementary
// patterns, in every pass.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
import bevy_pbr::prepass::bindings as prepass_bindings;
@if(PREPASS_PIPELINE)
import bevy_render::globals::Globals;

@if(!PREPASS_PIPELINE)
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::globals,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
// Debug draw modes (`render/draw.rs`, F7).
@if(!PREPASS_PIPELINE)
import package::shaders::draw::{face_colour, face_id, position_hash, wire_colour};
@if(!PREPASS_PIPELINE && VERTEX_LIGHT)
import package::shaders::daylight::{daylight, finish};

@if(FACE_PRIMITIVE_INDEX)
enable primitive_index;

// The prepass view layout has the globals at binding 1.
@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> globals: Globals;

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var albedo_atlas: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var albedo_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var normal_atlas: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var normal_sampler: sampler;
// x: seconds a crossfade takes.
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var<uniform> params: vec4<f32>;

// `impostors.rs` `VIEWS`.
const VIEWS: f32 = 8.0;
const TAU: f32 = 6.2831853;
// `globals.time` wraps after this many seconds.
const TIME_WRAP: f32 = 3600.0;

struct CardVertex {
    @builtin(instance_index) instance_index: u32,
    // The tree's root.
    @location(0) position: vec3<f32>,
    // Half width, height (world units), the tree's yaw, its tint.
    @location(1) card: vec4<f32>,
    // Bits 0–1: the corner (x, y); 2–4: the kind; 8–15: how much of the sun
    // reaches the tree; 16–23: its sky light.
    @location(2) corner: u32,
};

fn srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3(2.2));
}

fn unit_lum(c: vec3<f32>) -> vec3<f32> {
    return c / dot(c, vec3(0.3, 0.59, 0.11));
}

// `trees.rs` `leaves`: tinted, dried toward straw, turned to autumn's
// orange, red or gold, keeping the brightness.
fn leaves(c0: vec3<f32>, tint: f32, dry: f32, autumn: f32) -> vec3<f32> {
    var c = c0 * vec3(1.0 + 0.18 * tint, 1.0 + 0.06 * tint, 1.0 - 0.15 * tint);
    let l = dot(c, vec3(0.3, 0.59, 0.11));
    c = mix(c, unit_lum(srgb(vec3(0.55, 0.52, 0.18))) * l * 1.6, 0.45 * dry);
    var hue = srgb(vec3(0.88, 0.68, 0.12));
    if (tint < -0.33) {
        hue = srgb(vec3(0.72, 0.16, 0.08));
    } else if (tint < 0.33) {
        hue = srgb(vec3(0.85, 0.42, 0.08));
    }
    return mix(c, unit_lum(hue) * l * 1.3, autumn);
}

// The crossfade from a node's tag, as `trees.wesl` `fade`.
fn fade(tag: u32) -> f32 {
    if tag == 0u {
        return 2.0;
    }
    let start = f32((tag & 0x7fffffffu) - 1u) / 1000.0;
    var elapsed = globals.time - start;
    if elapsed < 0.0 {
        elapsed += TIME_WRAP;
    }
    let f = clamp(elapsed / params.x, 0.0, 1.0);
    return select(f, -1.0 - f, (tag & 0x80000000u) != 0u);
}

fn faded(v: f32, b: f32) -> bool {
    if v >= 2.0 {
        return false;
    }
    if v >= 0.0 {
        return v <= b;
    }
    return b < -1.0 - v;
}

// The card's horizontal direction toward the camera from `p`.
fn toward(p: vec3<f32>) -> vec3<f32> {
    let d = view.world_position.xz - p.xz;
    let l = length(d);
    let t = select(vec2(0.0, 1.0), d / l, l > 1e-4);
    return vec3(t.x, 0.0, t.y);
}

@vertex
fn vertex(v: CardVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let root = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0)).xyz;
    let t = toward(root);
    let right = vec3(t.z, 0.0, -t.x);
    let cx = f32(v.corner & 1u) * 2.0 - 1.0;
    let cy = f32((v.corner >> 1u) & 1u);
    let world = vec4(root + right * cx * v.card.x + vec3(0.0, cy * v.card.y, 0.0), 1.0);
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }
    @if(MOTION_VECTOR_PREPASS)
    out.previous_world_position = world;
    // The camera's azimuth round the tree, in its own frame: the views.
    let a = atan2(t.x, t.z) - v.card.z;
    let f = fract(a / TAU) * VIEWS;
    let i0 = u32(floor(f)) % u32(VIEWS);
    let i1 = (i0 + 1u) % u32(VIEWS);
    let kind = (v.corner >> 2u) & 7u;
    out.uv = vec2((cx + 1.0) * 0.5, 1.0 - cy);
    out.uv_b = vec2(fade(mesh_functions::get_tag(v.instance_index)), fract(f));
    // Leaves (`impostors.rs` `pack_leaves`): tint in z, dryness and autumn
    // in w (a hundredth apart; conifers and cacti keep their green).
    let code = u32(v.card.w + 0.5);
    let tint = f32(code % 101u) / 50.0 - 1.0;
    var autumn = code / 10201u;
    if (kind == 1u || kind == 3u || kind == 5u) {
        autumn = 0u;
    }
    out.color = vec4(f32(kind * u32(VIEWS) + i0), f32(kind * u32(VIEWS) + i1), tint, f32((code / 101u) % 101u + 101u * autumn));
    @if(!PREPASS_PIPELINE)
    out.world_normal = t;
    // (The fragment works the normal out: the tree's light has its place.)
    @if(!PREPASS_PIPELINE && VERTEX_LIGHT)
    out.world_normal = vec3(unpack4x8unorm(v.corner).yz, 0.0);
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v.instance_index;
    return out;
}

// A 4×4 ordered dither, 0 to 1.
fn bayer(p: vec2<f32>) -> f32 {
    let i = vec2<u32>(p) % vec2(4u);
    let m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    return (m[i.y * 4u + i.x] + 0.5) / 16.0;
}

// The two views' albedo and coverage, blended.
fn albedo(in: VertexOutput) -> vec4<f32> {
    let a = textureSample(albedo_atlas, albedo_sampler, in.uv, i32(in.color.x + 0.5));
    let b = textureSample(albedo_atlas, albedo_sampler, in.uv, i32(in.color.y + 0.5));
    return mix(a, b, in.uv_b.y);
}

fn discarded(in: VertexOutput, a: f32) -> bool {
    return faded(in.uv_b.x, bayer(in.position.xy)) || a < 0.5;
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if discarded(in, albedo(in).a) {
        discard;
    }
    var out: FragmentOutput;
    @if(NORMAL_PREPASS)
    out.normal = vec4(0.5, 1.0, 0.5, 1.0);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
    @if(MOTION_VECTOR_PREPASS) {
        let clip_position_t = view.unjittered_clip_from_world * in.world_position;
        let clip_position = clip_position_t.xy / clip_position_t.w;
        let previous_clip_position_t = prepass_bindings::previous_view_uniforms.clip_from_world * in.world_position;
        let previous_clip_position = previous_clip_position_t.xy / previous_clip_position_t.w;
        out.motion_vector = (clip_position - previous_clip_position) * vec2(0.5, -0.5);
    }
    return out;
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    if discarded(in, albedo(in).a) {
        discard;
    }
}

// Face colours (`render/draw.rs`): each triangle flat in a colour of its
// own, from its index in the node's mesh and the node's place, inside the
// tree's outline.
@if(!PREPASS_PIPELINE && DRAW_FACES)
@fragment
fn fragment(
    in: VertexOutput,
    @if(FACE_PRIMITIVE_INDEX) @builtin(primitive_index) primitive: u32,
) -> FragmentOutput {
    @if(!FACE_PRIMITIVE_INDEX)
    let primitive = 0u;
    if discarded(in, albedo(in).a) {
        discard;
    }
    let node = mesh_functions::get_world_from_local(in.instance_index)[3].xyz;
    var out: FragmentOutput;
    out.color = face_colour(face_id(position_hash(node), primitive), in.world_position.xyz);
    return out;
}

// Wireframe (`render/draw.rs`): each card's two triangles as lines (the
// whole quad, not the tree's outline), dark green, in the fog; the level
// crossfade still hides what it hides.
@if(!PREPASS_PIPELINE && DRAW_WIRE)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if faded(in.uv_b.x, bayer(in.position.xy)) {
        discard;
    }
    var out: FragmentOutput;
    out.color = wire_colour(vec3(0.0, 0.1, 0.02), in.world_position.xyz, in.position.xy);
    return out;
}

@if(!PREPASS_PIPELINE && !DRAW_FACES && !DRAW_WIRE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let c = albedo(in);
    if discarded(in, c.a) {
        discard;
    }
    // The baked normal is in card space: right, up, toward the camera.
    let n0 = textureSample(normal_atlas, normal_sampler, in.uv, i32(in.color.x + 0.5)).xyz;
    let n1 = textureSample(normal_atlas, normal_sampler, in.uv, i32(in.color.y + 0.5)).xyz;
    let nc = normalize(mix(n0, n1, in.uv_b.y) * 2.0 - 1.0);
    // The views are baked level. From above more of a crown's top is seen: its normals
    // are turned with the camera, as a ball's are, or the card would lack the lit tops
    // that the mesh had.
    let t = toward(in.world_position.xyz);
    let right = vec3(t.z, 0.0, -t.x);
    let to_eye = normalize(view.world_position - in.world_position.xyz);
    let n = normalize(right * nc.x + cross(to_eye, right) * nc.y + to_eye * nc.z);
    // The canopy (green texels; bark is brown or white) tinted, dried and
    // turned as `trees.rs` `colours` does.
    let code = u32(in.color.w + 0.5);
    var colour = c.rgb;
    if (c.g > c.r * 1.05 && c.g > c.b) {
        colour = leaves(c.rgb, in.color.z, f32(code % 101u) / 100.0, f32(code / 101u) / 100.0);
    }
    var out: FragmentOutput;
    @if(VERTEX_LIGHT) {
        out.color = finish(colour * daylight(n, in.world_normal.x, in.world_normal.y), in.world_position.xyz, in.position);
    }
    @if(!VERTEX_LIGHT) {
        var pbr_input = pbr_input_from_standard_material(in, is_front);
        pbr_input.world_normal = n;
        pbr_input.N = n;
        pbr_input.material.base_color = vec4(colour, 1.0);
        out.color = apply_pbr_lighting(pbr_input);
        out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    }
    return out;
}
