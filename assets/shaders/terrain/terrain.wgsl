// Terrain: each pixel takes one sample of one material's texture, but for the
// few near a border between materials, which take one per material there.
//
// - **One projection.** A triangle is textured from the side it faces most, so
//   its texture coordinates are two of the world's three, and the hardware's
//   own derivatives hold: the whole triangle, and so every quad, agrees.
// - **One material.** The mesher's vertices are of one material each. A
//   triangle whose three agree (`Varying::first`) needs no weights at all; the
//   others are height-blended (`border`): the texture's alpha is a height, and
//   the taller texel wins (pebbles over sand) instead of the two fading into mud.
// - **What changes slowly is in small maps**, not worked out here: the broad
//   noise (`render/terrain/broad.rs`), what the biome makes of the grass and
//   where the badlands are (`climate.rs`). Nor per vertex: far off there are as
//   many vertices as pixels, and a sample costs less than either.

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::{fog, view},
    pbr_functions::apply_fog,
    view_transformations::position_world_to_clip,
}
#ifdef TONEMAP_IN_SHADER
#import bevy_core_pipeline::tonemapping::{tone_mapping, screen_space_dither}
#import bevy_render::maths::powsafe
#endif
#ifdef TERRAIN_LIT
#import bevy_pbr::{
    forward_io::VertexOutput,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::apply_pbr_lighting,
}
#endif
// Debug draw modes (`render/draw.rs`, F7).
#import "shaders/draw.wgsl"::{face_colour, face_id, position_hash, wire_colour}

// The packed vertex (`render/terrain/material.rs`, `terrain_mesh`).
struct TerrainVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    // xyz: a smooth vertex's normal (zero for a flat one); w: the sky light
    // as 1-127, negative if flat.
    @location(1) normal: vec4<f32>,
    // Channels 0-3: grass, dirt, sand, stone.
    @location(2) weights: vec4<f32>,
    // Channels 4-7: deep stone, snow, gravel, moss.
    @location(3) weights2: vec4<f32>,
};

const GRASS: u32 = 0u;
const STONE: u32 = 3u;
const DEEP_STONE: u32 = 4u;

#ifdef DRAW_FACES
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

#ifdef FACE_PRIMITIVE_INDEX
@fragment
fn fragment(in: FaceOutput, @builtin(primitive_index) primitive: u32) -> @location(0) vec4<f32> {
#else
@fragment
fn fragment(in: FaceOutput) -> @location(0) vec4<f32> {
    let primitive = 0u;
#endif
    return face_colour(face_id(in.vertex, primitive), in.world_position);
}
#else
struct Varying {
    @builtin(position) position: vec4<f32>,
    // From the camera, so its derivatives stay exact near it.
    @location(0) offset: vec3<f32>,
    // The channel of a vertex's one material, over the triangle: where it is
    // `first`, the first vertex's, all three are of one.
    @location(1) channel: f32,
    @location(2) @interpolate(flat) first: f32,
    @location(3) weights: vec4<f32>,
    @location(4) weights2: vec4<f32>,
    // The normal's y, and how flat: `x + y * face.y` is the slope.
    @location(5) slope: vec2<f32>,
#ifdef TERRAIN_LIT
    // xyz: normal, w: 1 if flat.
    @location(7) normal: vec4<f32>,
    @location(8) sky: f32,
    @location(9) @interpolate(flat) instance_index: u32,
#endif
};

@group(2) @binding(100) var textures: texture_2d_array<f32>;
@group(2) @binding(101) var textures_sampler: sampler;
// yz: the climate map's world origin, w: one over its extent.
@group(2) @binding(102) var<uniform> params: vec4<f32>;
// The biome's tint of the grass round the camera (`render/terrain/climate.rs`:
// `Tint`), at (world.xz - params.yz) * params.w; its edge goes on outside.
@group(2) @binding(103) var climate: texture_2d<f32>;
@group(2) @binding(104) var climate_sampler: sampler;
// Copies of each material's texture per world unit.
@group(2) @binding(105) var<uniform> repeats: array<vec4<f32>, 2>;
// How much of the rock is badlands, as `climate` lies.
@group(2) @binding(106) var badlands: texture_2d<f32>;
// The broad noise (`render/terrain/broad.rs`).
@group(2) @binding(107) var broad: texture_2d<f32>;

// `broad::UNITS`, `climate::TINT_MAX`.
const BROAD_UNITS: f32 = 512.0;
const TINT_MAX: f32 = 2.0;

// Integer hash (PCG-style): `fract(sin(..))` loses precision at large
// coordinates (it broke the noise into squares).
fn ihash(v: u32) -> u32 {
    var n = v * 747796405u + 2891336453u;
    n = ((n >> ((n >> 28u) + 4u)) ^ n) * 277803737u;
    return (n >> 22u) ^ n;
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
    out.weights2 = v.weights2;
    out.slope = vec2(v.normal.y, select(0.0, 1.0, v.normal.w < 0.0));
    // One weight is 1, the others 0.
    out.channel = dot(v.weights, vec4(0.0, 1.0, 2.0, 3.0)) + dot(v.weights2, vec4(4.0, 5.0, 6.0, 7.0));
    out.first = out.channel;
#ifdef TERRAIN_LIT
    // Nodes are only moved and scaled evenly: normals keep their direction.
    // Not normalised: a flat vertex's is zero.
    out.normal = vec4(v.normal.xyz, select(0.0, 1.0, v.normal.w < 0.0));
    out.sky = (abs(v.normal.w) * 127.0 - 1.0) / 126.0;
    out.instance_index = v.instance_index;
#endif
    return out;
}

// How far apart heights must be for one material to fully cover another.
const BLEND_DEPTH: f32 = 0.18;

const LUMINANCE: vec3<f32> = vec3(0.3, 0.59, 0.11);

fn grass(c: vec3<f32>, world: vec3<f32>, slow: vec4<f32>) -> vec3<f32> {
    // Drifting between lush and dry, then as the biome has it.
    let own = c * mix(vec3(1.0), vec3(1.132, 1.048, 0.73), smoothstep(0.55, 0.9, slow.z));
    let biome = textureSampleLevel(climate, climate_sampler, (world.xz - params.yz) * params.w, 0.0);
    return own * biome.a + dot(own, LUMINANCE) * TINT_MAX * biome.rgb;
}

// What rock has beside its texture: strata, badlands, frost high up, ores.
fn rock(in: Varying, colour: vec3<f32>, world: vec3<f32>, slow: vec4<f32>, plain: bool) -> vec3<f32> {
    var c = colour;
    // Strata: bands a little lighter or warmer by height, wavering.
    let band = fract(world.y * 0.23 + 0.6 * slow.y);
    c *= mix(vec3(0.92, 0.9, 0.88), vec3(1.1, 1.05, 0.97), smoothstep(0.35, 0.45, band) * (1.0 - smoothstep(0.75, 0.85, band)));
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
    let far2 = dot(in.offset, in.offset);
    if (world.y < 160.0 && far2 < 110.0 * 110.0) {
        let cell = vec3<i32>(floor(world / 2.0));
        let h = f32(ihash(bitcast<u32>(cell.x) * 1597334673u ^ bitcast<u32>(cell.y) * 3812015801u ^ bitcast<u32>(cell.z) * 2798796415u) & 0xffffu) / 65535.0;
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
                let s = f32(ihash(bitcast<u32>(fine.x) * 2246822519u ^ bitcast<u32>(fine.y) * 3266489917u ^ bitcast<u32>(fine.z) * 668265263u) & 0xffffu) / 65535.0;
                let inner = 1.0 - smoothstep(0.7, 1.4, length(fract(world / 2.0) - 0.5) * 2.0);
                let size = (0.2 + 0.42 * s) * inner;
                let nugget = 1.0 - smoothstep(size - 0.08, size, length(fract(q) - 0.5));
                c = mix(c, ore * (0.6 + 2.0 * dot(c, LUMINANCE)), nugget * (1.0 - smoothstep(50.0, 110.0, sqrt(far2))));
            }
        }
    }
    return c;
}

// Where materials meet: each with any weight sampled, blended by height plus
// weight. Out of line of the others' quads, so the derivatives are passed.
//
// `grassy` of the grass is grass and the rest of it dirt, `snowy` of the snow
// snow and the rest stone.
fn border(in: Varying, world: vec3<f32>, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, slow: vec4<f32>, grassy: f32, snowy: f32) -> vec3<f32> {
    let a = in.weights;
    let b = in.weights2;
    var m = array<f32, 8>(a.x * grassy, a.y + a.x * (1.0 - grassy), a.z, a.w + b.y * (1.0 - snowy), b.x, b.y * snowy, b.z, b.w);
    var c: array<vec3<f32>, 8>;
    var h: array<f32, 8>;
    var top = -10.0;
    for (var i = 0; i < 8; i++) {
        h[i] = -10.0;
        if (m[i] > 0.01) {
            let r = repeats[i >> 2u][i & 3];
            let s = textureSampleGrad(textures, textures_sampler, uv * r, i, dx * r, dy * r);
            c[i] = s.rgb;
            h[i] = s.a + m[i];
            top = max(top, h[i]);
        }
    }
    top -= BLEND_DEPTH;
    var colour = vec3(0.0);
    var sum = 0.0;
    for (var i = 0; i < 8; i++) {
        let share = max(h[i] - top, 0.0);
        if (share > 0.0) {
            var s = c[i];
            if (i == 0) { s = grass(s, world, slow); }
            if (i == 3 || i == 4) { s = rock(in, s, world, slow, i == 3); }
            colour += s * share;
            sum += share;
        }
    }
    return colour / max(sum, 1e-4);
}

// A colour in the fog, on the screen (Bevy's `main_pass_post_lighting_processing`).
fn finish(colour: vec3<f32>, world: vec3<f32>, position: vec4<f32>) -> vec4<f32> {
    var out = vec4(colour, 1.0);
#ifdef DISTANCE_FOG
    out = apply_fog(fog, out, world, view.world_position);
#endif
#ifdef TONEMAP_IN_SHADER
    out = tone_mapping(out, view.color_grading);
#ifdef DEBAND_DITHER
    out = vec4(powsafe(powsafe(out.rgb, 1.0 / 2.2) + screen_space_dither(position.xy), 2.2), out.a);
#endif
#endif
    return out;
}

#ifdef TERRAIN_LIT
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
#ifdef VERTEX_COLORS
    v.color = vec4(1.0);
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    v.instance_index = in.instance_index;
#endif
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
#endif

// Wireframe lines' colour (`render/draw.rs`).
const WIRE: vec3<f32> = vec3(0.015, 0.02, 0.035);

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    let world = in.offset + view.world_position;
#ifdef DRAW_WIRE
    // The pipeline draws the triangles' edges as lines.
    return wire_colour(WIRE, world);
#else
#ifdef EXP_BARE
    // The least a pixel can do, to measure against.
    return vec4(0.13, 0.22, 0.07, 1.0);
#else
#ifdef EXP_FLAT
    // All but the texturing, to measure what that costs.
    return finish(vec3(0.13, 0.22, 0.07), world, in.position);
#else
#ifdef EXP_ONETAP
    // As above with one sample and nothing else.
    return finish(textureSample(textures, textures_sampler, world.xz * 0.03125, 0).rgb, world, in.position);
#else
    let dx = dpdx(in.offset);
    let dy = dpdy(in.offset);
    let face = cross(dx, dy);
    let steep = abs(face);
    // The two coordinates the triangle shows most of. Marching cubes makes many
    // at just 45 degrees, where rounding would choose pixel by pixel: so not there.
    let level = steep.y * 1.05 >= max(steep.x, steep.z);
    let sideways = steep.x * 1.05 > steep.z;
    let uv = select(vec2(select(world.x, world.z, sideways), -world.y), world.xz, level);

    var colour: vec3<f32>;
    let slow = textureSample(broad, textures_sampler, (world.xz + world.y * 0.37) / BROAD_UNITS);
    var one = abs(in.channel - in.first) < 0.002;
    // Grass gives way to dirt on steep ground, at a ragged line; snow holds on
    // a little steeper, and higher up steeper still, then shows the rock.
    var grassy = 1.0;
    var snowy = 1.0;
    if (!one || in.first == 0.0 || in.first == 5.0) {
        let up = in.slope.x + in.slope.y * steep.y * inverseSqrt(dot(face, face)) + 0.22 * (slow.y - 0.5);
        grassy = smoothstep(0.5, 0.72, up);
        let alpine = smoothstep(380.0, 560.0, world.y);
        snowy = smoothstep(0.3 - 0.14 * alpine, 0.55 - 0.18 * alpine, up);
        one = one && select(snowy, grassy, in.first == 0.0) == 1.0;
    }
    if (one) {
        let channel = u32(in.first);
        colour = textureSample(textures, textures_sampler, uv * repeats[channel >> 2u][channel & 3u], channel).rgb;
        if (channel == GRASS) {
            colour = grass(colour, world, slow);
        } else if (channel == STONE || channel == DEEP_STONE) {
            colour = rock(in, colour, world, slow, channel == STONE);
        }
    } else {
        let along = select(vec2(select(dx.x, dx.z, sideways), -dx.y), dx.xz, level);
        let down = select(vec2(select(dy.x, dy.z, sideways), -dy.y), dy.xz, level);
        colour = border(in, world, uv, along, down, slow, grassy, snowy);
    }
    // Patches a little lighter or darker.
    colour *= 0.79 + 0.26 * slow.x + 0.1 * slow.y;
#ifdef TERRAIN_LIT
    let toward_eye = select(face, -face, dot(face, in.offset) > 0.0);
    colour = lit(in, world, normalize(toward_eye), colour);
#endif
    return finish(colour, world, in.position);
#endif
#endif
#endif
#endif
}
#endif
