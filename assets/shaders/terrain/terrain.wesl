// Terrain: each pixel takes one sample of one material's texture, but for the
// few near a border: between materials, sides or patches of rock. They take two, or three.
//
// - **One projection**, two of the world's three coordinates: the side the smooth
//   normal points to most. It is a function of the place, so where another side takes
//   over, in a narrow band (`SIDE_BAND`), the two are blended by height near the camera.
// - **One material.** The mesher's vertices are of one material each. A
//   triangle whose three agree needs no more; near the others' borders, and near
//   the camera, a second is blended in by height, which is the texture's alpha: the
//   taller texel wins (pebbles over sand) instead of the two fading into mud.
// - **Rock in shifted patches** (`PATCHES`), so that its copies don't line up.
// - **What changes slowly is in small maps**, not worked out here: the broad
//   noise (`render/terrain/broad.rs`), what the biome makes of the grass and
//   where the badlands are (`climate.rs`). Nor per vertex: far off there are as
//   many vertices as pixels, and a sample costs less than either.
// - **Light is the vertices'** (`vertex_light`; `docs/plans/graphics/lighting.md`):
//   a colour the texel is multiplied by, linear, before the haze. No tone
//   mapping: in the sun the screen shows the texture times the light, and land
//   in full haze is the sky's colour. Not with the old light (`TERRAIN_LIT`).

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::{fog, view},
    pbr_functions::apply_fog,
    view_transformations::position_world_to_clip,
};
@if(TONEMAP_IN_SHADER)
import bevy_core_pipeline::tonemapping::screen_space_dither;
@if(TONEMAP_IN_SHADER && TERRAIN_LIT)
import bevy_core_pipeline::tonemapping::tone_mapping;
@if(TONEMAP_IN_SHADER)
import bevy_render::maths::powsafe;
@if(TERRAIN_LIT)
import bevy_pbr::render::{
    forward_io::VertexOutput,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::apply_pbr_lighting,
};
// Debug draw modes (`render/draw.rs`, F7).
import package::shaders::draw::{face_colour, face_id, position_hash, wire_colour};

@if(FACE_PRIMITIVE_INDEX)
enable primitive_index;

// The packed vertex (`render/terrain/material.rs`, `terrain_mesh`).
struct TerrainVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    // xyz: the smooth normal, a flat vertex's too; w: the sky light as 1-127,
    // negative if flat.
    @location(1) normal: vec4<f32>,
    // Channels 0-3: grass, dirt, sand, stone.
    @location(2) weights: vec4<f32>,
    // Channels 4-6: deep stone, snow, gravel. w is no weight: moss, channel 7, is what the
    // others leave of 1; the byte is the two lights of `sun_torch`.
    @location(3) weights2: vec4<f32>,
};

const GRASS: u32 = 0u;
const SAND: u32 = 2u;
const STONE: u32 = 3u;
const DEEP_STONE: u32 = 4u;
const SNOW: u32 = 5u;

@if(DRAW_FACES) {
// Face colours (`render/draw.rs`): each triangle flat in a colour of its
// own, from its index in the mesh and its provoking vertex's position (a
// node's parts share their transform). Nothing else is worked out.
struct FaceOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    // The vertex's world position, hashed; flat: the provoking vertex's.
    @location(1) @interpolate(flat) vertex: u32,
};

@vertex
fn vertex(v: TerrainVertex) -> FaceOutput {
    var out: FaceOutput;
    // As below and as the depth prepass, so the depth matches it exactly.
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0));
    out.position = position_world_to_clip(world.xyz);
    out.world_position = world.xyz;
    out.vertex = position_hash(world.xyz);
    return out;
}

@fragment
fn fragment(
    in: FaceOutput,
    @if(FACE_PRIMITIVE_INDEX) @builtin(primitive_index) primitive: u32,
) -> @location(0) vec4<f32> {
    @if(!FACE_PRIMITIVE_INDEX)
    let primitive = 0u;
    return face_colour(face_id(in.vertex, primitive), in.world_position);
}
}

@if(!DRAW_FACES) {
struct Varying {
    @builtin(position) position: vec4<f32>,
    // 16 numbers, and no more: each costs, on a GTX 1060
    // (`docs/research/terrain-texturing.md`).
    //
    // From the camera, so its derivatives stay exact near it.
    @location(0) offset: vec3<f32>,
    // Channels 0-3.
    @location(1) weights: vec4<f32>,
    // xyz: channels 4-6; the last is what they leave of 1. w: the smooth normal's y,
    // a flat vertex's too: a triangle may have both kinds, and this is blended over it.
    @location(2) rest: vec4<f32>,
    // The smooth normal's x and z: the side a texture is seen from.
    @location(6) slope: vec2<f32>,
    // What the texel is multiplied by (`vertex_light`).
    @if(!TERRAIN_LIT)
    @location(3) light: vec3<f32>,
    // xyz: normal, w: 1 if flat.
    @if(TERRAIN_LIT)
    @location(3) normal: vec4<f32>,
    @if(TERRAIN_LIT)
    @location(4) sky: f32,
    @if(TERRAIN_LIT)
    @location(5) @interpolate(flat) instance_index: u32,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var textures_sampler: sampler;
// yz: the climate map's world origin, w: one over its extent.
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> params: vec4<f32>;
// The biome's tint of the grass round the camera (`render/terrain/climate.rs`:
// `Tint`), at (world.xz - params.yz) * params.w; its edge goes on outside.
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var climate: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var climate_sampler: sampler;
// Copies of each material's texture per world unit.
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var<uniform> repeats: array<vec4<f32>, 2>;
// How much of the rock is badlands, as `climate` lies.
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var badlands: texture_2d<f32>;
// The broad noise (`render/terrain/broad.rs`).
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var broad: texture_2d<f32>;

// `broad::UNITS`, `climate::TINT_MAX` (a test compares them).
const BROAD_UNITS: f32 = 512.0;
const TINT_MAX: f32 = 2.0;

// Integer hash (PCG-style): `fract(sin(..))` loses precision at large
// coordinates (it broke the noise into squares).
fn ihash(v: u32) -> u32 {
    var n = v * 747796405u + 2891336453u;
    n = ((n >> ((n >> 28u) + 4u)) ^ n) * 277803737u;
    return (n >> 22u) ^ n;
}

// The light, as multipliers of a texel in linear light. White in the shade is blue, in the
// sun warm; torch light is orange, and reads as itself where there is no other.
const SUN_COLOUR: vec3<f32> = vec3(1.15, 0.95, 0.55);
const SHADE_COLOUR: vec3<f32> = vec3(0.55, 0.62, 0.80);
const TORCH_COLOUR: vec3<f32> = vec3(1.30, 0.80, 0.42);
// `atlas_world::sun::SUN_DIR` (a test compares them).
const SUN_DIR: vec3<f32> = vec3(-0.57735026, 0.57735026, 0.57735026);

// The two lights a vertex has in one byte (`atlas_mesh::packed`), each 0 to 1: x, how much of
// the sun reaches it (the low four bits); y, torch light (the high ones).
fn sun_torch(byte: f32) -> vec2<f32> {
    let b = u32(byte * 255.0 + 0.5);
    return vec2(f32(b & 15u), f32(b >> 4u)) / 15.0;
}

// A vertex's light: the shade by its sky light `a` (no floor: no sky, black), the sun by how
// much of it reaches the vertex and how the smooth normal faces it (a flat vertex's too), and
// the torches'. A sum, so blending it over a triangle is blending its parts.
fn vertex_light(normal: vec4<f32>, byte: f32) -> vec3<f32> {
    let lights = sun_torch(byte);
    // 1 to 127: 1 is none, and comes out as 0 exactly.
    let a = max(round(abs(normal.w) * 127.0) - 1.0, 0.0) / 126.0;
    let n = normal.xyz * inverseSqrt(max(dot(normal.xyz, normal.xyz), 1e-8));
    let facing = max(dot(n, SUN_DIR), 0.0);
    return SHADE_COLOUR * a + SUN_COLOUR * (lights.x * facing) + TORCH_COLOUR * lights.y;
}

@vertex
fn vertex(v: TerrainVertex) -> Varying {
    var out: Varying;
    // As the depth prepass works it out, so the depths are equal.
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0)).xyz;
    out.position = position_world_to_clip(world);

    out.offset = world - view.world_position;
    out.weights = v.weights;
    out.slope = v.normal.xz;
    out.rest = vec4(v.weights2.xyz, v.normal.y);
    @if(!TERRAIN_LIT)
    {
        out.light = vertex_light(v.normal, v.weights2.w);
    }
    @if(TERRAIN_LIT) {
        // Nodes are only moved and scaled evenly: normals keep their direction.
        // Not normalised: a flat vertex's is zero.
        out.normal = select(vec4(v.normal.xyz, 0.0), vec4(0.0, 0.0, 0.0, 1.0), v.normal.w < 0.0);
        out.sky = (abs(v.normal.w) * 127.0 - 1.0) / 126.0;
        out.instance_index = v.instance_index;
    }
    return out;
}

// How far apart heights must be for one material to fully cover another.
const BLEND_DEPTH: f32 = 0.18;
// How far from the camera materials and patches are blended, in units.
const BLEND_REACH: f32 = 150.0;

const LUMINANCE: vec3<f32> = vec3(0.3, 0.59, 0.11);

fn grass(c: vec3<f32>, world: vec3<f32>, slow: vec4<f32>) -> vec3<f32> {
    // Drifting between lush and dry, then as the biome has it.
    let own = c * (1.0 + slow.z * vec3(0.132, 0.048, -0.27));
    let biome = textureSampleLevel(climate, climate_sampler, (world.xz - params.yz) * params.w, 0.0);
    return own * biome.a + dot(own, LUMINANCE) * TINT_MAX * biome.rgb;
}

// What rock has beside its texture: strata, badlands, frost high up, ores.
fn rock(colour: vec3<f32>, world: vec3<f32>, slow: vec4<f32>, plain: bool) -> vec3<f32> {
    var c = colour;
    // Strata: bands a little lighter or warmer by height, wavering.
    let band = fract(world.y * 0.23 + 0.6 * slow.y);
    c *= vec3(0.92, 0.9, 0.88) + vec3(0.18, 0.15, 0.09) * clamp(2.5 - 10.0 * abs(band - 0.6), 0.0, 1.0);
    // Bare rock high up turns cold and pale, with frost in its hollows.
    if (world.y > 340.0) {
        c = mix(c, c * vec3(0.92, 1.0, 1.12) + vec3(0.06, 0.07, 0.09), 0.8 * smoothstep(340.0, 600.0, world.y));
    }
    // Badlands: terracotta bands by height, waving a little across the land,
    // the stone's own texture kept as shading.
    let bad = textureSampleLevel(badlands, climate_sampler, (world.xz - params.yz) * params.w, 0.0).x;
    if (plain && bad > 0.01) {
        let band = bitcast<u32>(i32(floor((world.y + 4.2 * (slow.w - 0.5)) / 2.7)));
        let r = f32(ihash(band * 1597334673u) & 0xffffu) / 65535.0;
        var layer = vec3(0.55, 0.22, 0.08);
        layer = select(layer, vec3(0.40, 0.12, 0.06), r > 0.3);
        layer = select(layer, vec3(0.62, 0.46, 0.30), r > 0.55);
        layer = select(layer, vec3(0.34, 0.15, 0.07), r > 0.72);
        layer = select(layer, vec3(0.66, 0.34, 0.14), r > 0.86);
        let shade = clamp(dot(c, LUMINANCE) * 2.4, 0.55, 1.4);
        c = mix(c, layer * shade, bad * 0.9);
    }
    // Ores (`docs/design/caves-and-mountains.md`, shader only): specks clustered
    // in 2-unit cells, each kind below its depth and rarer the richer: coal,
    // iron, gold, diamond. Faded out far off, where a speck is under a pixel and
    // the clusters read as dirt on the rock.
    let offset = world - view.world_position;
    let far2 = dot(offset, offset);
    if (world.y < 160.0 && far2 < 110.0 * 110.0) {
        let cell = vec3<i32>(floor(world / 2.0));
        let h = f32(ihash((bitcast<u32>(cell.x) * 1597334673u) ^ (bitcast<u32>(cell.y) * 3812015801u) ^ (bitcast<u32>(cell.z) * 2798796415u)) & 0xffffu) / 65535.0;
        if (h < 0.158) {
            var ore = vec3(-1.0);
            if (h < 0.1) {
                ore = vec3(0.03, 0.03, 0.035);
            } else if (h < 0.14 && world.y < 60.0) {
                ore = vec3(0.72, 0.36, 0.16);
            } else if (h >= 0.14 && h < 0.152 && world.y < 0.0) {
                ore = vec3(0.95, 0.72, 0.12);
            } else if (h >= 0.152 && world.y < -50.0) {
                ore = vec3(0.3, 0.9, 0.85);
            }
            if (ore.x >= 0.0) {
                // Nuggets on a finer lattice, smaller toward the cell's edge so a
                // cluster reads as one; the rock's own light and dark on them.
                let q = world / 0.4;
                let fine = vec3<i32>(floor(q));
                let s = f32(ihash((bitcast<u32>(fine.x) * 2246822519u) ^ (bitcast<u32>(fine.y) * 3266489917u) ^ (bitcast<u32>(fine.z) * 668265263u)) & 0xffffu) / 65535.0;
                let inner = 1.0 - smoothstep(0.7, 1.4, length(fract(world / 2.0) - 0.5) * 2.0);
                let size = (0.2 + 0.42 * s) * inner;
                let nugget = 1.0 - smoothstep(size - 0.08, size, length(fract(q) - 0.5));
                c = mix(c, ore * (0.6 + 2.0 * dot(c, LUMINANCE)), nugget * (1.0 - smoothstep(50.0, 110.0, sqrt(far2))));
            }
        }
    }
    return c;
}

// Rock is laid in patches, each the texture shifted elsewhere, so that no copy lies
// beside its like. The patches are bands of a slow noise, `PATCHES` over its whole
// range, that also climb with the height: 10 to 25 units wide. They are of the place
// and not of the side the texture is seen from, so both projections change at one line.
const PATCHES: f32 = 6.0;
const PATCH_CLIMB: f32 = 0.06;
// How far a patch goes on under its neighbour, in bands (a unit or two).
const PATCH_EDGE: f32 = 0.12;

// How near the second side of a slope must be to its first to be blended in: as much of
// the smooth normal's length.
const SIDE_BAND: f32 = 0.15;

fn shift(band: f32) -> vec2<f32> {
    let h = ihash(bitcast<u32>(i32(band)));
    return vec2(f32(h & 0xffffu), f32(h >> 16u)) / 65536.0;
}

// Two of three coordinates: what is seen from side 0 (x), 1 (y, from above) or 2 (z).
fn seen(p: vec3<f32>, side: u32) -> vec2<f32> {
    return select(vec2(select(p.x, p.z, side == 0u), -p.y), p.xz, side == 1u);
}

// Which side a texture is seen from, and the next one, with its share of the pixel:
// 0 to a half. The weights go to zero at the band's edge, and the third side's with
// them, so nothing steps where the sides change places.
struct Sides {
    first: u32,
    second: u32,
    share: f32,
}

fn sides(normal: vec2<f32>, face: vec3<f32>) -> Sides {
    // A facet at a crease can lie far from the smooth normal. From a side it hardly shows,
    // a texture would smear down it, so that side is out there, with a hard edge.
    let shows = smoothstep(vec3(0.2), vec3(0.45), abs(face) * inverseSqrt(max(dot(face, face), 1e-30)));
    let n = shows * vec3(abs(normal.x), sqrt(max(1.0 - dot(normal, normal), 0.0)), abs(normal.y));
    let most = max(n.x, max(n.y, n.z));
    var w = max(n - most + SIDE_BAND, vec3(0.0));
    w -= min(w.x, min(w.y, w.z));
    var out: Sides;
    out.first = select(select(2u, 0u, n.x >= n.z), 1u, n.y >= max(n.x, n.z));
    let others = w * vec3(f32(out.first != 0u), f32(out.first != 1u), f32(out.first != 2u));
    out.second = select(select(2u, 0u, others.x > 0.0), 1u, others.y > 0.0);
    out.share = (others.x + others.y + others.z) / (w.x + w.y + w.z + 1e-5);
    return out;
}

// What a pixel's textures are read by. The derivatives are passed, because
// neighbouring pixels can be of materials of other sizes, other sides and patches.
struct Place {
    world: vec3<f32>,
    dx: vec3<f32>,
    dy: vec3<f32>,
    sides: Sides,
    patches: f32,
}

fn sample_side(p: Place, channel: u32, side: u32, moved: vec2<f32>) -> vec4<f32> {
    let size = repeats[channel >> 2u][channel & 3u];
    return textureSampleGrad(textures, textures_sampler, seen(p.world, side) * size + moved, channel, seen(p.dx, side) * size, seen(p.dy, side) * size);
}

// A material's texel. One sample, or two where `blend` and another side or another
// patch comes in: of the two the one with the larger share, less the other's, so that it
// is at nothing where they change places. The taller texel wins.
fn sample_at(p: Place, channel: u32, blend: bool) -> vec4<f32> {
    let rock = channel == STONE || channel == DEEP_STONE;
    let band = floor(p.patches);
    let over = p.patches - band;
    var moved = vec2(0.0);
    if (rock) { moved = shift(band); }
    let texel = sample_side(p, channel, p.sides.first, moved);
    if (!blend) { return texel; }
    let side = p.sides.share;
    let piece = select(0.0, max(0.5 - 0.5 * min(over, 1.0 - over) / PATCH_EDGE, 0.0), rock);
    let lead = abs(side - piece);
    if (lead < 0.004) { return texel; }
    // Of the four (either side in either patch) the largest two, less the third.
    let share = lead / (lead + (1.0 - max(side, piece)) * (1.0 - 2.0 * min(side, piece)));
    var other: vec4<f32>;
    if (side > piece) {
        other = sample_side(p, channel, p.sides.second, moved);
    } else {
        other = sample_side(p, channel, p.sides.first, shift(select(band - 1.0, band + 1.0, over > 0.5)));
    }
    let higher = (texel.a - other.a) * min(1.0, 5.0 * share) + 1.0 - 2.0 * share;
    return mix(other, texel, clamp(0.5 + 0.5 * higher / BLEND_DEPTH, 0.0, 1.0));
}

// The snow's and the sand's textures are over the ceiling the light leaves room for
// (`#cad1df`, `docs/plans/graphics/art-guide.md`) and burn out in the sun: brought down here,
// the sand by one number, so that its hue stays.
const SNOW_TONE: vec3<f32> = vec3(0.70, 0.73, 0.79);
const SAND_TONE: f32 = 0.85;

// A material as it is here: its texture's colour, and what the place makes of it.
fn look(channel: u32, colour: vec3<f32>, world: vec3<f32>, slow: vec4<f32>) -> vec3<f32> {
    if (channel == GRASS) { return grass(colour, world, slow); }
    if (channel == STONE || channel == DEEP_STONE) { return rock(colour, world, slow, channel == STONE); }
    @if(!TERRAIN_LIT)
    {
        if (channel == SNOW) { return colour * SNOW_TONE; }
        if (channel == SAND) { return colour * SAND_TONE; }
    }
    return colour;
}

// The two heaviest materials: their weights and channels, the heaviest first.
struct Two {
    weight: vec2<f32>,
    channel: vec2<u32>,
}

fn put(two: ptr<function, Two>, weight: f32, channel: u32) {
    if (weight > (*two).weight.x) {
        (*two).weight = vec2(weight, (*two).weight.x);
        (*two).channel = vec2(channel, (*two).channel.x);
    } else if (weight > (*two).weight.y) {
        (*two).weight.y = weight;
        (*two).channel.y = channel;
    }
}

// A colour in the fog, on the screen (Bevy's `main_pass_post_lighting_processing`).
fn finish(colour: vec3<f32>, world: vec3<f32>, position: vec4<f32>) -> vec4<f32> {
    var out = vec4(colour, 1.0);
    @if(DISTANCE_FOG)
    out = apply_fog(fog, out, world, view.world_position, position.xy);
    @if(TONEMAP_IN_SHADER && TERRAIN_LIT)
    out = tone_mapping(out, view.color_grading);
    @if(TONEMAP_IN_SHADER && DEBAND_DITHER)
    out = vec4(powsafe(powsafe(out.rgb, 1.0 / 2.2) + screen_space_dither(position.xy), 2.2), out.a);
    return out;
}

@if(TERRAIN_LIT) {
// The old light (`--experiment lit`, `render/light/mod.rs`).

// Hemisphere fill, in the same units as `AmbientLight::brightness`: sky
// from above, warm bounce from the ground below.
const HEMI: f32 = 700.0;
const SKY_FILL: vec3<f32> = vec3(0.62, 0.74, 1.0);
const GROUND_FILL: vec3<f32> = vec3(0.55, 0.5, 0.36);

fn lit(in: Varying, world: vec3<f32>, face: vec3<f32>, colour: vec3<f32>) -> vec3<f32> {
    let n = normalize(in.normal.xyz + in.normal.w * face);
    var v: VertexOutput;
    v.position = in.position;
    v.world_position = vec4(world, 1.0);
    v.world_normal = n;
    @if(VERTEX_COLORS)
    v.color = vec4(1.0);
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    v.instance_index = in.instance_index;
    var pbr_input = pbr_input_from_standard_material(v, true);
    pbr_input.world_normal = n;
    pbr_input.N = n;
    pbr_input.material.base_color = vec4(colour, 1.0);
    // Sky light dims the ambient and the sky fill, on Minecraft's curve (a
    // fifth less per level): caves go dark, overhangs dim. The sun is left
    // to the shadows.
    let sky = pow(0.8, 15.0 * (1.0 - clamp(in.sky, 0.0, 1.0)));
    pbr_input.diffuse_occlusion = vec3(sky);
    let hemi = mix(GROUND_FILL, SKY_FILL, n.y * 0.5 + 0.5);
    return apply_pbr_lighting(pbr_input).rgb + colour * hemi * HEMI * view.exposure * sky;
}
}

// The channel of a triangle whose vertices are all of one material: its weight is 1
// (moss: all others' are 0), so it is 7 less what each is under it.
fn own_channel(a: vec4<f32>, r: vec3<f32>) -> u32 {
    return u32(7.5 - dot(a, vec4(7.0, 6.0, 5.0, 4.0)) - dot(r, vec3(3.0, 2.0, 1.0)));
}

// Wireframe lines' colour (`render/draw.rs`).
const WIRE: vec3<f32> = vec3(0.015, 0.02, 0.035);

// The pipeline draws the triangles' edges as lines.
@if(DRAW_WIRE)
@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    return wire_colour(WIRE, in.offset + view.world_position, in.position.xy);
}

// The least a pixel can do, to measure against.
@if(!DRAW_WIRE && EXP_BARE)
@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    return vec4(0.13, 0.22, 0.07, 1.0);
}

// All but the texturing, to measure what that costs.
@if(!DRAW_WIRE && !EXP_BARE && EXP_FLAT)
@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    return finish(vec3(0.13, 0.22, 0.07), in.offset + view.world_position, in.position);
}

// As above with one sample and nothing else.
@if(!DRAW_WIRE && !EXP_BARE && !EXP_FLAT && EXP_ONETAP)
@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    let world = in.offset + view.world_position;
    return finish(textureSample(textures, textures_sampler, world.xz * 0.03125, 0).rgb, world, in.position);
}

// The least that is still each triangle's own material on its own side.
@if(!DRAW_WIRE && !EXP_BARE && !EXP_FLAT && !EXP_ONETAP && EXP_LEAST)
@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    let world = in.offset + view.world_position;
    let side = sides(in.slope, cross(dpdx(in.offset), dpdy(in.offset)));
    let channel = own_channel(in.weights, in.rest.xyz);
    return finish(textureSample(textures, textures_sampler, seen(world, side.first) * repeats[channel >> 2u][channel & 3u], channel).rgb, world, in.position);
}

@if(!DRAW_WIRE && !EXP_BARE && !EXP_FLAT && !EXP_ONETAP && !EXP_LEAST)
@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    let offset = in.offset;
    let world = offset + view.world_position;
    let dx = dpdx(offset);
    let dy = dpdy(offset);
    let face = cross(dx, dy);
    let side = sides(in.slope, face);

    // Each vertex is of one material: where all three are of the same, that is all.
    var a = in.weights;
    let r = in.rest.xyz;
    var two = Two(vec2(1.0, 0.0), vec2(own_channel(a, r)));
    let squares = dot(a, a) + dot(r, r);
    let one = squares > 0.99 || squares < 1e-4;
    let slow = textureSample(broad, textures_sampler, (world.xz + world.y * 0.37) / BROAD_UNITS);
    // Grass gives way to dirt on steep ground, at a ragged line; snow holds on a
    // little steeper, and higher up steeper still, then shows the rock.
    if (!one || two.channel.x == GRASS || two.channel.x == SNOW) {
        let up = in.rest.w + 0.22 * (slow.y - 0.5);
        if (!one || up < 0.72) {
            let grassy = smoothstep(0.5, 0.72, up);
            let alpine = smoothstep(380.0, 560.0, world.y);
            let snowy = smoothstep(0.3 - 0.14 * alpine, 0.55 - 0.18 * alpine, up);
            var b = vec4(r, 1.0 - dot(a, vec4(1.0)) - dot(r, vec3(1.0)));
            a = vec4(a.x * grassy, a.y + a.x * (1.0 - grassy), a.z, a.w + b.y * (1.0 - snowy));
            b.y *= snowy;
            two = Two(vec2(0.0), vec2(0u));
            put(&two, a.x, 0u); put(&two, a.y, 1u); put(&two, a.z, 2u); put(&two, a.w, 3u);
            put(&two, b.x, 4u); put(&two, b.y, 5u); put(&two, b.z, 6u); put(&two, b.w, 7u);
        }
    }

    let channel = two.channel.x;
    let near = dot(offset, offset) < BLEND_REACH * BLEND_REACH;
    let place = Place(world, dx, dy, side, slow.w * PATCHES + world.y * PATCH_CLIMB);
    let texel = sample_at(place, channel, near);
    var colour = look(channel, texel.rgb, world, slow);
    // Near a border the second one too, blended by height plus weight. Farther than
    // `BLEND_REACH` the line between the two is as sharp either way.
    if (two.weight.y > 0.01 && near) {
        let other = two.channel.y;
        // One sample of it, so three in all at most.
        let second = sample_at(place, other, false);
        let higher = texel.a + two.weight.x - second.a - two.weight.y;
        // The taller covers the other wholly once it is `BLEND_DEPTH` over it.
        let shares = max(BLEND_DEPTH - max(vec2(-higher, higher), vec2(0.0)), vec2(0.0));
        colour = mix(colour, look(other, second.rgb, world, slow), shares.y / (shares.x + shares.y));
    }
    // Patches a little lighter or darker.
    colour *= 0.75 + 0.5 * slow.x;
    // Where two sides are blended: red, the more the nearer to halves.
    @if(EXP_BAND)
    colour = mix(colour, vec3(0.9, 0.05, 0.05), select(0.0, 0.3 + side.share, near && side.share > 0.004));
    @if(!TERRAIN_LIT) {
        colour *= in.light;
    }
    @if(TERRAIN_LIT)
    colour = lit(in, world, normalize(select(face, -face, dot(face, offset) > 0.0)), colour);
    return finish(colour, world, in.position);
}
}
