// Trees and bushes near by (`render/foliage/models`): an instance a tree of a shared model,
// its leaves and bark from one texture array, cut out at half alpha, with the model's baked
// occlusion.
//
// The vertex stage and the dithers are the grass's (`trees.wesl`): wind in every pass alike,
// canopies dithered away right in front of the camera, and level changes crossfaded from the
// instance's tag. The full and middle shapes of a near tree are swapped by Bevy's visibility
// ranges.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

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
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
// Debug draw modes (`render/draw.rs`, F7).
@if(!PREPASS_PIPELINE)
import package::shaders::draw::{face_colour, face_id, position_hash, wire_colour};

@if(FACE_PRIMITIVE_INDEX)
enable primitive_index;

// The prepass view layout has the globals at binding 1.
@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> globals: Globals;

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var pictures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var pictures_sampler: sampler;
// x: the wind's strength; y: seconds a crossfade takes.
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> params: vec4<f32>;

// `globals.time` wraps after this many seconds.
const TIME_WRAP: f32 = 3600.0;

// `material.rs`.
struct ModelVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    // Layer, sway, occlusion, flags; each in 1/255.
    @location(3) data: vec4<f32>,
};

// The wind's push at world `p` for a vertex swaying `w` (0 to 1): as the trees of
// `trees.wesl` sway.
fn sway(p: vec3<f32>, w: f32) -> vec3<f32> {
    let t = globals.time;
    let phase = dot(p.xz, vec2(0.071, 0.053));
    let gust = 0.6 + 0.4 * sin(t * 0.35 + dot(p.xz, vec2(0.011, 0.007)));
    let s = 0.65 * sin(t * 1.6 + phase) + 0.35 * sin(t * 2.7 + phase * 1.7);
    return vec3(0.8, 0.0, 0.6) * s * 0.35 * gust * w * params.x;
}

// The crossfade from an instance's tag (`instances.rs` `tag`): 2 for none, `f` in 0..1 fading
// in, `-1 - f` fading out (f: how far along).
fn fade(tag: u32) -> f32 {
    let ticks = tag & 0xfffffu;
    if ticks == 0u {
        return 2.0;
    }
    var elapsed = globals.time - f32(ticks - 1u) * 0.004;
    if elapsed < 0.0 {
        elapsed += TIME_WRAP;
    }
    let f = clamp(elapsed / params.y, 0.0, 1.0);
    return select(f, -1.0 - f, (tag & 0x100000u) != 0u);
}

@vertex
fn vertex(v: ModelVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    var world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0));
    world = vec4(world.xyz + sway(world.xyz, v.data.y), 1.0);
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }
    @if(MOTION_VECTOR_PREPASS)
    out.previous_world_position = world;
    let tag = mesh_functions::get_tag(v.instance_index);
    let layer = round(v.data.x * 255.0);
    let flags = u32(v.data.w * 255.0 + 0.5);
    // uv: the picture's; uv_b: the crossfade and the layer (from 256 on, a leaf's).
    out.uv = v.uv;
    out.uv_b = vec2(fade(tag), layer + 256.0 * f32(flags & 1u));
    // The colour: occlusion, tint, dryness, autumn.
    let tint = f32((tag >> 21u) & 15u) / 7.5 - 1.0;
    let dry = f32((tag >> 25u) & 7u) / 7.0;
    let autumn = select(0.0, f32((tag >> 28u) & 15u) / 15.0, (flags & 2u) != 0u);
    out.color = vec4(v.data.z, tint, dry, autumn);
    @if(!PREPASS_PIPELINE)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal.xyz, v.instance_index);
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v.instance_index;
    @if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(v.instance_index, world_from_local[3]);
    return out;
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

// A 4×4 ordered dither, 0 to 1.
fn bayer(p: vec2<f32>) -> f32 {
    let i = vec2<u32>(p) % vec2(4u);
    let m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    return (m[i.y * 4u + i.x] + 0.5) / 16.0;
}

// How much to keep at `p`, 0 to 1: nothing right in front of the camera.
fn keep(p: vec3<f32>) -> f32 {
    // Shadow views are orthographic: everything stays.
    if view.clip_from_view[3][3] == 1.0 {
        return 1.0;
    }
    return smoothstep(1.5, 4.0, distance(p, view.world_position));
}

fn picture(in: VertexOutput) -> vec4<f32> {
    let layer = i32(in.uv_b.y + 0.5) % 256;
    return textureSample(pictures, pictures_sampler, in.uv, layer);
}

// Discards what the cut-out and the dithers hide.
fn cut(in: VertexOutput, alpha: f32) {
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    let b = bayer(in.position.xy);
    if alpha < 0.5 || faded(in.uv_b.x, b) || keep(in.world_position.xyz) <= b {
        discard;
    }
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    cut(in, picture(in).a);
    var out: FragmentOutput;
    @if(NORMAL_PREPASS)
    out.normal = vec4(0.5, 1.0, 0.5, 1.0);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
    @if(MOTION_VECTOR_PREPASS) {
        let clip_position_t = view.unjittered_clip_from_world * in.world_position;
        let clip_position = clip_position_t.xy / clip_position_t.w;
        let previous_clip_position_t = prepass_bindings::previous_view_uniforms.clip_from_world * in.previous_world_position;
        let previous_clip_position = previous_clip_position_t.xy / previous_clip_position_t.w;
        out.motion_vector = (clip_position - previous_clip_position) * vec2(0.5, -0.5);
    }
    return out;
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    cut(in, picture(in).a);
}

@if(!PREPASS_PIPELINE && DRAW_FACES)
@fragment
fn fragment(
    in: VertexOutput,
    @if(FACE_PRIMITIVE_INDEX) @builtin(primitive_index) primitive: u32,
) -> FragmentOutput {
    @if(!FACE_PRIMITIVE_INDEX)
    let primitive = 0u;
    cut(in, picture(in).a);
    let tree = mesh_functions::get_world_from_local(in.instance_index)[3].xyz;
    var out: FragmentOutput;
    out.color = face_colour(face_id(position_hash(tree), primitive), in.world_position.xyz);
    return out;
}

// Wireframe: the triangles' edges, the whole card, not its cut-out.
@if(!PREPASS_PIPELINE && DRAW_WIRE)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    cut(in, 1.0);
    var out: FragmentOutput;
    out.color = wire_colour(vec3(0.0, 0.1, 0.02), in.world_position.xyz, in.position.xy);
    return out;
}

fn srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3(2.2));
}

fn unit_lum(c: vec3<f32>) -> vec3<f32> {
    return c / dot(c, vec3(0.3, 0.59, 0.11));
}

// A leaf's colour tinted (-1..1: yellower to bluer), dried toward straw and turned to
// autumn's orange, red or gold (picked by the tint), keeping its brightness. `cards.wesl`
// has the same.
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

@if(!PREPASS_PIPELINE && !DRAW_FACES && !DRAW_WIRE)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let texel = picture(in);
    cut(in, texel.a);
    var colour = texel.rgb;
    if in.uv_b.y > 255.5 {
        colour = leaves(colour, in.color.y, in.color.z, in.color.w);
    }
    colour *= in.color.x;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = vec4(colour, 1.0);
    var out: FragmentOutput;
    if ((pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u) {
        // Lighting off (`render/light/mod.rs`).
        out.color = main_pass_post_lighting_processing(pbr_input, pbr_input.material.base_color);
        return out;
    }
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
