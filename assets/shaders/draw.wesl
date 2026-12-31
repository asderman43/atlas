// Debug draw modes (`render/draw.rs`, F7): a triangle's flat colour from its
// ID (`DRAW_FACES`), and the colour of a wireframe line (`DRAW_WIRE`).
// Imported by path by the terrain, tree and card shaders, main pass only.

import bevy_pbr::render::{
    mesh_view_bindings::{fog, view},
    pbr_functions::apply_fog,
};

// Integer hash (PCG-style), as the terrain's `ihash`.
fn draw_hash(v: u32) -> u32 {
    var n = v * 747796405u + 2891336453u;
    n = ((n >> ((n >> 28u) + 4u)) ^ n) * 277803737u;
    return (n >> 22u) ^ n;
}

// A position's bits, hashed.
fn position_hash(p: vec3<f32>) -> u32 {
    return draw_hash(bitcast<u32>(p.x) ^ draw_hash(bitcast<u32>(p.y) ^ draw_hash(bitcast<u32>(p.z))));
}

// A triangle's ID: something constant over it and its mesh (`base`) with
// its index in the mesh.
fn face_id(base: u32, primitive: u32) -> u32 {
    return draw_hash(base ^ draw_hash(primitive + 0x9e3779b9u));
}

// The colour for ID `id`: a hashed hue, strong and bright, so neighbours
// differ at a glance; shaded a little by a fixed sun on the triangle's face
// (from the derivatives of `world`) so the shape still reads.
fn face_colour(id: u32, world: vec3<f32>) -> vec4<f32> {
    let h = draw_hash(id);
    let hue = f32(h & 0xffffu) / 65535.0;
    let sat = 0.55 + 0.45 * f32((h >> 16u) & 0xffu) / 255.0;
    let val = 0.65 + 0.35 * f32((h >> 24u) & 0xffu) / 255.0;
    let k = (vec3(0.0, 4.0, 2.0) + hue * 6.0) % 6.0;
    let rgb = val * (1.0 - sat * clamp(min(k, 4.0 - k), vec3(0.0), vec3(1.0)));
    var face = normalize(cross(dpdx(world), dpdy(world)));
    face = select(face, -face, dot(face, view.world_position - world) < 0.0);
    let sun = normalize(vec3(-0.55, 0.62, 0.55));
    return vec4(rgb * (0.6 + 0.4 * max(dot(face, sun), 0.0)), 1.0);
}

// A wireframe line of colour `base` at `world` and the pixel `at`, in the scene's
// distance fog, so far lines fade into the sky as the terrain does.
fn wire_colour(base: vec3<f32>, world: vec3<f32>, at: vec2<f32>) -> vec4<f32> {
    @if(DISTANCE_FOG)
    return apply_fog(fog, vec4(base, 1.0), world, view.world_position.xyz, at);
    @else
    return vec4(base, 1.0);
}
