// Trees and grass (`render/foliage/trees.rs`): packed vertex colours, with flat
// faces from the position's derivatives.
//
// - **Trees have the terrain's light** (`VERTEX_LIGHT`, `daylight.wesl`), one for
//   the whole tree, in its vertices (`atlas_world::land::trees`); no tone mapping,
//   as the terrain. Grass has no light yet: its own colours, tone mapped. Bevy's
//   PBR lights both with `--experiment lit` only.
// - Wind: the colour's alpha is how much a vertex sways (trees under a
//   half, grass over); every pass sways alike, or the depth prepass and
//   the shadows would disagree with what is drawn. Alpha 1 (255) marks
//   glowing cave mushrooms instead: unswayed, faded like grass, lit by
//   their own colour.
// - Grass fades out with distance, by a dither.
// - Canopies are dithered away within a few units of the camera (flying
//   through a tree), in the depth prepass too, or its depth would still
//   hide what is behind. The sun's shadow pass (an orthographic view)
//   keeps every leaf, so shadows don't flicker.
// - Level changes crossfade (`docs/design/far-trees.md`): a node's `MeshTag` says
//   when its trees began fading in or out; the two sides dither on
//   complementary patterns, so each pixel shows one of them. In every pass,
//   shadows included, or the shadow would pop instead.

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
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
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

// x: the wind's strength; y: seconds a crossfade takes; zw unused.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> wind: vec4<f32>;

// `globals.time` wraps after this many seconds.
const TIME_WRAP: f32 = 3600.0;

// How bright glowing vertices are, over their lighting.
const GLOW: f32 = 0.9;

// Grass is drawn to here, faded out over the last stretch.
const GRASS_FAR: vec2<f32> = vec2(75.0, 50.0);

// The packed vertex (`trees.rs`, `foliage_mesh`).
struct TreeVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    // rgb: sRGB colour; a: sway (trees 0–0.5, grass 0.5–1).
    @location(1) color: vec4<f32>,
    // Its tree's: x, how much of the sun gets there; y, sky light.
    @if(VERTEX_LIGHT)
    @location(2) light: vec4<f32>,
};

// The wind's push at world `p` for a vertex swaying `w` (0 to 1).
fn sway(p: vec3<f32>, w: f32, grass: bool) -> vec3<f32> {
    let t = globals.time;
    // Gusts roll across the land; each spot sways at its own phase.
    let phase = dot(p.xz, vec2(0.071, 0.053));
    let gust = 0.6 + 0.4 * sin(t * 0.35 + dot(p.xz, vec2(0.011, 0.007)));
    let s = 0.65 * sin(t * 1.6 + phase) + 0.35 * sin(t * 2.7 + phase * 1.7);
    let amount = select(0.35, 0.18, grass) * gust * w * wind.x;
    return vec3(0.8, 0.0, 0.6) * s * amount;
}

@vertex
fn vertex(v: TreeVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    var world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0));
    let grass = v.color.a > 0.5;
    let glow = v.color.a > 254.5 / 255.0;
    let w = select(select(v.color.a * 2.0, v.color.a * 2.0 - 1.0, grass), 0.0, glow);
    world = vec4(world.xyz + sway(world.xyz, w, grass), 1.0);
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }
    @if(MOTION_VECTOR_PREPASS)
    out.previous_world_position = world;
    // uv.x: 1 for grass, 2 glowing; uv.y: the crossfade (`fade`).
    out.uv = vec2(select(select(0.0, 1.0, grass), 2.0, glow), fade(mesh_functions::get_tag(v.instance_index)));
    @if(!PREPASS_PIPELINE) {
        // No normal: the fragment works it out. The tree's light has its place.
        out.world_normal = vec3(0.0, 1.0, 0.0);
        @if(VERTEX_LIGHT)
        out.world_normal = vec3(v.light.xy, 0.0);
        out.color = vec4(pow(v.color.rgb, vec3(2.2)), 1.0);
    }
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v.instance_index;
    return out;
}

// The crossfade from a node's tag: 0 for none, else bit 31 set when fading
// out and the fade's start in ms (of `globals.time`) plus 1 below. Returns
// 2 for none, `f` in 0..1 fading in, `-1 - f` fading out (f: how far along).
fn fade(tag: u32) -> f32 {
    if tag == 0u {
        return 2.0;
    }
    let start = f32((tag & 0x7fffffffu) - 1u) / 1000.0;
    var elapsed = globals.time - start;
    if elapsed < 0.0 {
        elapsed += TIME_WRAP;
    }
    let f = clamp(elapsed / wind.y, 0.0, 1.0);
    return select(f, -1.0 - f, (tag & 0x80000000u) != 0u);
}

// Whether the crossfade hides this pixel: fading in it shows where the
// dither is under `f`, fading out where it isn't, so the two never overlap.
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

// How much to keep at `p`, 0 to 1.
fn keep(p: vec3<f32>, grass: bool) -> f32 {
    // Shadow views are orthographic: everything stays.
    if view.clip_from_view[3][3] == 1.0 {
        return 1.0;
    }
    let eye = view.world_position;
    let far = distance(p, eye);
    if grass {
        return smoothstep(GRASS_FAR.x, GRASS_FAR.y, far);
    }
    return smoothstep(1.5, 4.0, far);
}

fn discarded(in: VertexOutput) -> bool {
    let b = bayer(in.position.xy);
    return faded(in.uv.y, b) || keep(in.world_position.xyz, in.uv.x > 0.5) <= b;
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if discarded(in) {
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
        let previous_clip_position_t = prepass_bindings::previous_view_uniforms.clip_from_world * in.previous_world_position;
        let previous_clip_position = previous_clip_position_t.xy / previous_clip_position_t.w;
        out.motion_vector = (clip_position - previous_clip_position) * vec2(0.5, -0.5);
    }
    return out;
}

// Depth only: no outputs, just the discard.
@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    if discarded(in) {
        discard;
    }
}

// Face colours (`render/draw.rs`): each triangle flat in a colour of its
// own, from its index in the node's mesh and the node's place. What the
// dithers hide stays hidden.
@if(!PREPASS_PIPELINE && DRAW_FACES)
@fragment
fn fragment(
    in: VertexOutput,
    @if(FACE_PRIMITIVE_INDEX) @builtin(primitive_index) primitive: u32,
) -> FragmentOutput {
    @if(!FACE_PRIMITIVE_INDEX)
    let primitive = 0u;
    if discarded(in) {
        discard;
    }
    let node = mesh_functions::get_world_from_local(in.instance_index)[3].xyz;
    var out: FragmentOutput;
    out.color = face_colour(face_id(position_hash(node), primitive), in.world_position.xyz);
    return out;
}

// Wireframe (`render/draw.rs`): the triangles' edges as lines, dark green,
// in the fog; the dithers (grass's distance, canopies by the camera, level
// crossfades) still hide what they hide.
@if(!PREPASS_PIPELINE && DRAW_WIRE)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if discarded(in) {
        discard;
    }
    var out: FragmentOutput;
    out.color = wire_colour(vec3(0.0, 0.1, 0.02), in.world_position.xyz, in.position.xy);
    return out;
}

// The normal of the flat face at `world`, toward the camera (blades are seen from both sides).
@if(!PREPASS_PIPELINE && !DRAW_FACES && !DRAW_WIRE)
fn face_at(world: vec3<f32>) -> vec3<f32> {
    let face = normalize(cross(dpdx(world), dpdy(world)));
    return select(face, -face, dot(face, view.world_position - world) < 0.0);
}

@if(!PREPASS_PIPELINE && !DRAW_FACES && !DRAW_WIRE && VERTEX_LIGHT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    // Before the discard: derivatives need the pixels beside.
    let face = face_at(in.world_position.xyz);
    if discarded(in) {
        discard;
    }
    let light = daylight(face, in.world_normal.x, in.world_normal.y);
    var out: FragmentOutput;
    out.color = finish(in.color.rgb * light, in.world_position.xyz, in.position);
    return out;
}

@if(!PREPASS_PIPELINE && !DRAW_FACES && !DRAW_WIRE && !VERTEX_LIGHT)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    if discarded(in) {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    // Grass leans to the ground's up, so a lawn shades like the ground under it.
    let face = face_at(in.world_position.xyz);
    let n = select(face, normalize(face * 0.35 + vec3(0.0, 1.0, 0.0)), in.uv.x > 0.5 && in.uv.x < 1.5);
    pbr_input.world_normal = n;
    pbr_input.N = n;
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);
    var out: FragmentOutput;
    if ((pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u) {
        // Lighting off (`render/light/mod.rs`).
        out.color = main_pass_post_lighting_processing(pbr_input, pbr_input.material.base_color);
        return out;
    }
    out.color = apply_pbr_lighting(pbr_input);
    if in.uv.x > 1.5 {
        // Glowing: its own colour, as bright as a lit surface.
        out.color = vec4(out.color.rgb + in.color.rgb * GLOW, out.color.a);
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
