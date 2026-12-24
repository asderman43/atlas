// Terrain: PBR lighting over a triplanar, height-blended mix of per-material
// textures.
//
// The vertex colour carries material weights 0–3 (grass, dirt, sand,
// stone) and the tangent slot 4–7 (deep stone, snow, gravel, moss), written
// by the mesher. Three things keep it from looking like
// one tile stamped a thousand times:
//
// - **Anti-tiling**: ragged, texel-aligned patches, each with its own
//   texture variant, quarter-turn or mirror, and whole-texel offset
//   (`untiled`).
// - **Macro variation**: broad patches of brightness and, on grass, hue.
// - **Height blending**: each texture's alpha is a height. Where materials
//   meet, the taller texel wins (blades over dirt, pebbles over sand)
//   instead of the two fading into mud. Grass turns to dirt on steep slopes
//   the same way, at a noisy threshold.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
}
// Debug draw modes (`render/draw.rs`, F7).
#import "shaders/draw.wgsl"::{face_colour, face_id, position_hash, wire_colour}

// The packed vertex (`terrain_material.rs`, `terrain_mesh`).
struct TerrainVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    // xyz: a smooth vertex's normal (zero for a flat one); w: 1 if flat.
    @location(1) normal: vec4<f32>,
    @location(2) weights: vec4<f32>,
    @location(3) weights2: vec4<f32>,
};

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
@vertex
fn vertex(v: TerrainVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4(v.position, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    // Nodes are only translated and uniformly scaled: normals keep their
    // direction. Not normalised: a flat vertex's is zero.
    out.world_normal = v.normal.xyz;
    // uv.x: 1 if flat; uv.y: the sky light, 0 to 1 (`world/light.rs`),
    // packed in w as 1–127, negative when flat.
    out.uv = vec2(select(0.0, 1.0, v.normal.w < 0.0), (abs(v.normal.w) * 127.0 - 1.0) / 126.0);
    out.color = v.weights;
    out.world_tangent = v.weights2;
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = v.instance_index;
#endif
    return out;
}
#endif

@group(2) @binding(100) var textures: texture_2d_array<f32>;
@group(2) @binding(101) var textures_sampler: sampler;
@group(2) @binding(102) var<uniform> params: vec4<f32>;
// Heat and moisture round the camera (`render/climate.rs`), at
// (world.xz - params.yz) * params.w; outside it, the start's (0.5, 0.5).
@group(2) @binding(103) var climate: texture_2d<f32>;
@group(2) @binding(104) var climate_sampler: sampler;

// Texels per texture repeat.
const TEXELS: f32 = 32.0;
// Stone is sampled at these fractions of the others' scale, in regions
// picked by world-space noise: one slab size over a whole mountain reads as
// a cobbled wall, however the patches are varied.
const STONE_SCALE: f32 = 0.5;
const STONE_LARGE: f32 = 0.3;
// Hemisphere fill, in the same units as `AmbientLight::brightness`: sky
// from above, warm bounce from the ground below.
const HEMI: f32 = 700.0;
const SKY_FILL: vec3<f32> = vec3(0.62, 0.74, 1.0);
const GROUND_FILL: vec3<f32> = vec3(0.55, 0.5, 0.36);

// How far apart heights must be for one material to fully cover another.
const BLEND_DEPTH: f32 = 0.18;

// A lattice point's value in [0, 1], from the integer hash below.
// `fract(sin(dot(..)) * 43758)` was used here, and broke the noise into
// hard-edged squares in play: at these coordinates the GPU's `sin` is
// imprecise and the factor magnifies the error, so a lattice corner hashed
// differently from the cells on either side of it.
fn hash(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p + 0.5));
    return f32(ihash(bitcast<u32>(i.x) * 1597334673u ^ bitcast<u32>(i.y) * 3812015801u) & 0xffffffu) / 16777215.0;
}

fn noise(p: vec2<f32>) -> f32 {
#ifdef EXP_NONOISE
    return 0.5;
#else
    let i = floor(p);
    let f = fract(p);
    // Quintic, so the lattice doesn't show as creases.
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
#endif
}

// Two rotated octaves, stretched to fill [0, 1].
fn fbm(p: vec2<f32>) -> f32 {
    let q = mat2x2<f32>(0.8, 0.6, -0.6, 0.8) * p * 2.03 + 13.7;
    let v = 0.65 * noise(p) + 0.35 * noise(q);
    return smoothstep(0.25, 0.75, v);
}

// A sample with the gradients of the unshifted coordinates, so the random
// offsets don't cause mip seams.
//
// Pixel-art filtering: the sampler is linear, and the coordinate is pulled
// to the nearest texel centre except within one screen pixel of a texel
// edge. Magnified, texels stay hard-edged squares with an antialiased
// one-pixel edge; near one texel per pixel and below, it is plain trilinear
// filtering. Nearest filtering instead flips whole texels as the camera
// moves by less than a pixel: the shimmer seen on the ground.
fn tap(layer: i32, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {
    let x = uv * TEXELS;
    // Texels per screen pixel, per axis.
    let footprint = max((abs(gx) + abs(gy)) * TEXELS, vec2(1e-4));
    let edge = floor(x + 0.5);
    let pulled = edge + clamp((x - edge) / min(footprint, vec2(1.0)), vec2(-0.5), vec2(0.5));
    return textureSampleGrad(textures, textures_sampler, pulled / TEXELS, layer, gx, gy);
}

// Integer hash (PCG-style): `fract(sin(..))` loses precision at large
// coordinates.
fn ihash(v: u32) -> u32 {
    var n = v * 747796405u + 2891336453u;
    n = ((n >> ((n >> 28u) + 4u)) ^ n) * 277803737u;
    return (n >> 22u) ^ n;
}

// Texture variants per material (`textures::VARIANTS`).
const VARIANTS: i32 = 4;
// Patch size, in texture repeats. Under one repeat, so a point one repeat
// away is nearly always in another patch: at 1.3, mid-range views still
// correlated at the repeat (0.24 over a 0.11 floor; now flat).
const PATCH: f32 = 0.8;

// `uv` turned by orientation `o`: bit 2 mirrors, bits 0-1 turn by quarter
// turns. Whole texels map to whole texels, so the pixel grid stays intact.
fn orient(uv: vec2<f32>, o: u32) -> vec2<f32> {
    var q = select(uv, vec2(-uv.x, uv.y), (o & 4u) != 0u);
    switch (o & 3u) {
        case 1u: { q = vec2(-q.y, q.x); }
        case 2u: { q = -q; }
        case 3u: { q = vec2(q.y, -q.x); }
        default: {}
    }
    return q;
}

// One planar projection of material `material`, without visible repetition.
//
// The plane is cut into patches about `PATCH` repeats across, with ragged
// borders: a noise warp, plus a per-texel jitter, evaluated per texel so the
// borders follow the pixel grid. Each patch draws its own variant of the
// material, turned or mirrored one of 8 ways and shifted by a whole number
// of texels: 4 x 8 x 1024 combinations, picked by hashing the patch. (Quilez's
// technique 3, which this replaced, had 8.)
fn untiled(material: i32, uv: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>) -> vec4<f32> {
#ifdef EXP_PLAINTAP
    return tap(material * VARIANTS, uv, gx, gy);
#else
    let texel = floor(uv * TEXELS) / TEXELS;
    let warp = vec2(noise(texel * 0.8 + 3.1), noise(texel * 0.8 + 17.7)) - 0.5;
    let ti = vec2<i32>(floor(texel * TEXELS));
    let jag = f32(ihash(bitcast<u32>(ti.x) * 1597334673u ^ bitcast<u32>(ti.y) * 3812015801u) & 255u) / 255.0 - 0.5;
    let cell = vec2<i32>(floor(texel / PATCH + warp * 0.9 + jag * 0.06));
    let r = ihash(bitcast<u32>(cell.x) * 1597334673u ^ bitcast<u32>(cell.y) * 3812015801u ^ u32(material) * 2654435761u);
    let layer = material * VARIANTS + i32(r & 3u);
    let o = (r >> 2u) & 7u;
    let offset = vec2(f32((r >> 5u) & 31u), f32((r >> 10u) & 31u)) / TEXELS;
    return tap(layer, orient(uv, o) + offset, orient(gx, o), orient(gy, o));
#endif
}

// Triplanar: colour in rgb, height in a.
fn triplanar(layer: i32, p: vec3<f32>, w: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    var c = vec4(0.0);
#ifdef EXP_TRI1
    if (w.y >= w.x && w.y >= w.z) { c = untiled(layer, p.xz, dx.xz, dy.xz); }
    else if (w.x >= w.z) { c = untiled(layer, vec2(p.z, -p.y), vec2(dx.z, -dx.y), vec2(dy.z, -dy.y)); }
    else { c = untiled(layer, vec2(p.x, -p.y), vec2(dx.x, -dx.y), vec2(dy.x, -dy.y)); }
#else
    if (w.x > 0.01) { c += w.x * untiled(layer, vec2(p.z, -p.y), vec2(dx.z, -dx.y), vec2(dy.z, -dy.y)); }
    if (w.y > 0.01) { c += w.y * untiled(layer, p.xz, dx.xz, dy.xz); }
    if (w.z > 0.01) { c += w.z * untiled(layer, vec2(p.x, -p.y), vec2(dx.x, -dx.y), vec2(dy.x, -dy.y)); }
#endif
    return c;
}

// Stone (`layer` 3) or deep stone (4): two scales height-blended by a slow
// world-space mask, so a mountainside shows slabs of very different sizes,
// with strata bands over both.
fn stone(layer: i32, world: vec3<f32>, p: vec3<f32>, w: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    // Height-blended, so where the scales meet one's slabs overlap the
    // other's instead of the two fading into a double image.
    let region = fbm(world.xz * 0.012 + vec2(world.y * 0.008, 51.0));
    // The scale the region favours is sampled first. Heights are in
    // [0, 1], so the other's blend height is at most 1 plus its share: if
    // the first already tops that by BLEND_DEPTH, the other's weight is
    // exactly zero and it isn't sampled (most of a mountainside).
    var fine = vec4(0.0);
    var large = vec4(0.0);
    var hf = -10.0;
    var hl = -10.0;
#ifdef EXP_STONE1
    if (region < 0.5) { fine = triplanar(layer, p * STONE_SCALE, w, dx * STONE_SCALE, dy * STONE_SCALE); hf = 1.0; }
    else { large = triplanar(layer, p * STONE_LARGE + 41.0, w, dx * STONE_LARGE, dy * STONE_LARGE); hl = 1.0; }
#else
    if (region < 0.5) {
        fine = triplanar(layer, p * STONE_SCALE, w, dx * STONE_SCALE, dy * STONE_SCALE);
        hf = fine.a + (1.0 - region);
        if (hf < 1.0 + region + BLEND_DEPTH) {
            large = triplanar(layer, p * STONE_LARGE + 41.0, w, dx * STONE_LARGE, dy * STONE_LARGE);
            hl = large.a + region;
        }
    } else {
        large = triplanar(layer, p * STONE_LARGE + 41.0, w, dx * STONE_LARGE, dy * STONE_LARGE);
        hl = large.a + region;
        if (hl < 2.0 - region + BLEND_DEPTH) {
            fine = triplanar(layer, p * STONE_SCALE, w, dx * STONE_SCALE, dy * STONE_SCALE);
            hf = fine.a + (1.0 - region);
        }
    }
#endif
    let wf = max(hf - max(hf, hl) + BLEND_DEPTH, 0.0);
    let wl = max(hl - max(hf, hl) + BLEND_DEPTH, 0.0);
    let c = (fine * wf + large * wl) / max(wf + wl, 1e-4);
    // Strata: bands a little lighter or warmer by height, wavering.
    let band = fract(world.y * 0.23 + 0.6 * fbm(world.xz * 0.05));
    let strata = mix(vec3(0.92, 0.9, 0.88), vec3(1.1, 1.05, 0.97), smoothstep(0.35, 0.45, band) * (1.0 - smoothstep(0.75, 0.85, band)));
    let warm = select(vec3(1.06, 1.01, 0.95), vec3(1.0), layer == 4);
    return vec4(c.rgb * strata * warm, c.a);
}

// Wireframe lines' colour (`render/draw.rs`).
const WIRE: vec3<f32> = vec3(0.015, 0.02, 0.035);

#ifndef DRAW_FACES
#ifdef DRAW_WIRE
// Wireframe (`render/draw.rs`): the pipeline draws the triangles' edges as
// lines; each is one colour, in the fog.
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    var out: FragmentOutput;
    out.color = wire_colour(WIRE, in.world_position.xyz);
    return out;
}
#else
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let world = in.world_position.xyz;
    // Flat corners take the triangle's face normal, from the position's
    // derivatives (facing the camera: back faces are culled); smooth ones
    // their normal, interpolated as before.
    var face = normalize(cross(dpdx(world), dpdy(world)));
    face = select(face, -face, dot(face, view.world_position - world) < 0.0);
    let n = normalize(in.world_normal + in.uv.x * face);
    pbr_input.world_normal = n;
    pbr_input.N = n;
    let p = world * params.x;
    // Derivatives up front, in uniform control flow.
    let dx = dpdx(p);
    let dy = dpdy(p);
    // Sharp projection weights: crisp seams, as hand-textured terrain has.
    var w = pow(abs(n), vec3(6.0));
    w = w / (w.x + w.y + w.z);

#ifdef EXP_FLAT
    // ATLAS_EXP=flatterrain: lighting only, to measure the texturing's cost.
    pbr_input.material.base_color = vec4(0.4, 0.5, 0.3, 1.0);
    var flat_out: FragmentOutput;
    flat_out.color = main_pass_post_lighting_processing(pbr_input, apply_pbr_lighting(pbr_input));
    return flat_out;
#else
    // Weights per channel (`Material::channel`).
    var m: array<f32, 8>;
#ifdef VERTEX_COLORS
    m[0] = in.color.r; m[1] = in.color.g; m[2] = in.color.b; m[3] = in.color.a;
    m[4] = in.world_tangent.x; m[5] = in.world_tangent.y; m[6] = in.world_tangent.z; m[7] = in.world_tangent.w;
#else
    m[0] = 1.0;
#endif
    var total = 0.0;
    for (var i = 0; i < 8; i++) {
        m[i] = max(m[i], 0.0);
        total += m[i];
    }
    for (var i = 0; i < 8; i++) {
        m[i] = m[i] / max(total, 1e-4);
    }

    // Broad noise, in world units, for slope thresholds and macro colour.
    let flat_p = world.xz + vec2(world.y * 0.37);
    let broad = fbm(flat_p * 0.11);
    let macro_n = fbm(flat_p * 0.031 + 7.0);

    // Grass gives way to dirt on steep ground, at a ragged line; moss and
    // snow hold on a little steeper, then give way to the rock under them.
    let up = smoothstep(0.5, 0.72, n.y + 0.22 * (broad - 0.5));
    m[1] += m[0] * (1.0 - up);
    m[0] *= up;
    // High up (above 380) snow clings to steeper faces still.
    let alpine = smoothstep(380.0, 560.0, world.y);
    let clings = smoothstep(0.3 - 0.14 * alpine, 0.55 - 0.18 * alpine, n.y + 0.22 * (broad - 0.5));
    m[3] += m[5] * (1.0 - clings);
    m[5] *= clings;

    // Sample each material present; blend by height plus weight. The
    // heaviest goes first: heights are in [0, 1], so a material whose best
    // (1 + weight) is BLEND_DEPTH under the heaviest's actual height gets
    // exactly no share, and isn't sampled.
    var c: array<vec4<f32>, 8>;
    var h: array<f32, 8>;
    var first = 0;
    for (var i = 1; i < 8; i++) {
        if (m[i] > m[first]) {
            first = i;
        }
    }
    var top = -10.0;
    for (var j = 0; j < 8; j++) {
        // `first`, then the rest in order (0 again stands for `first`).
        let i = select(select(j, first, j == 0), 0, j == first && first != 0);
        h[i] = -10.0;
        if (m[i] <= 0.01 || (j > 0 && 1.0 + m[i] <= top - BLEND_DEPTH)) {
            continue;
        }
        if (i == 3 || i == 4) {
            c[i] = stone(i, world, p, w, dx, dy);
        } else {
            c[i] = triplanar(i, p, w, dx, dy);
        }
        h[i] = c[i].a + m[i];
        top = max(top, h[i]);
    }
    top -= BLEND_DEPTH;
    var colour = vec3(0.0);
    var sum = 0.0;
    var grassy = 0.0;
    var stony = 0.0;
    var deep_share = 0.0;
    for (var i = 0; i < 8; i++) {
        let b = max(h[i] - top, 0.0);
        colour += c[i].rgb * b;
        sum += b;
        if (i == 0) {
            grassy = b;
        }
        if (i == 3) {
            stony = b;
        }
        if (i == 4) {
            deep_share = b;
        }
    }
    colour /= max(sum, 1e-4);
    grassy /= max(sum, 1e-4);
    stony /= max(sum, 1e-4);
    deep_share /= max(sum, 1e-4);
    // Bare rock high up turns cold and pale, with frost in its hollows.
    let rocky = (m[3] + m[4]) * smoothstep(340.0, 600.0, world.y);
    colour = mix(colour, colour * vec3(0.92, 1.0, 1.12) + vec3(0.06, 0.07, 0.09), rocky * 0.8);

    // Macro variation: patches a little lighter or darker; grass also
    // drifts between lush and dry.
    colour *= 0.84 + 0.26 * macro_n + 0.1 * (broad - 0.5);
    // (Its noise only where there is grass: the shader's cost is mostly
    // noise, `docs/research/frame-pacing.md`.)
    if (grassy > 0.0) {
        let dry = smoothstep(0.55, 0.9, fbm(flat_p * 0.024 + 31.0)) * grassy;
        colour = mix(colour, colour * vec3(1.22, 1.08, 0.55), dry * 0.6);
    }
    // Biomes (`docs/design/biomes.md`, the same weights as `Climate::biome`):
    // savanna grass is straw, plains a paler green, wet forest deep green.
    var hm = vec2(0.5);
    let uv = (world.xz - params.yz) * params.w;
    if (params.w > 0.0 && all(uv > vec2(0.0)) && all(uv < vec2(1.0))) {
        hm = textureSampleLevel(climate, climate_sampler, uv, 0.0).xy;
    }
    let hot = smoothstep(0.56, 0.66, hm.x);
    let arid = smoothstep(0.49, 0.39, hm.y);
    let desert = hot * arid;
    let tundra = smoothstep(0.36, 0.27, hm.x);
    let savanna = smoothstep(0.6, 0.68, hm.x) * (1.0 - desert);
    let temperate = 1.0 - min(desert + savanna + tundra, 1.0);
    let lush = smoothstep(0.6, 0.7, hm.y) * temperate;
    let plains = smoothstep(0.42, 0.33, hm.y) * temperate;
    // Toward each biome's grass colour at the grass's own brightness
    // (multiplying a saturated green by yellow stays green).
    let lum = dot(colour, vec3(0.3, 0.59, 0.11));
    var goal = colour;
    goal = mix(goal, vec3(0.80, 0.66, 0.26) * lum * 2.3, min(savanna + desert, 1.0));
    goal = mix(goal, vec3(0.62, 0.78, 0.28) * lum * 1.9, plains * 0.75);
    goal = mix(goal, vec3(0.22, 0.62, 0.30) * lum * 1.8, lush * 0.7);
    goal = mix(goal, vec3(0.45, 0.66, 0.52) * lum * 1.9, tundra * 0.6);
    // Under autumn woods (`Climate::biome` `autumn`): olive, toward gold.
    let autumn = smoothstep(0.47, 0.41, hm.x) * (1.0 - tundra) * smoothstep(0.4, 0.5, hm.y);
    goal = mix(goal, vec3(0.62, 0.62, 0.22) * lum * 2.0, autumn * 0.55);
    colour = mix(colour, goal, grassy);
    // Badlands: hot, dry rock in terracotta bands by height, waving a
    // little across the land, the stone's own texture kept as shading.
    let bad = min(desert + 0.5 * savanna, 1.0) * stony;
    if (bad > 0.01) {
        let wave = 3.0 * (noise(world.xz / 55.0) - 0.5) + 1.2 * (noise(world.xz / 13.0 + 9.0) - 0.5);
        let k = floor((world.y + wave) / 2.7);
        let r = hash(vec2(k, 7.0));
        var band = vec3(0.55, 0.22, 0.08);
        band = select(band, vec3(0.40, 0.12, 0.06), r > 0.3);
        band = select(band, vec3(0.62, 0.46, 0.30), r > 0.55);
        band = select(band, vec3(0.34, 0.15, 0.07), r > 0.72);
        band = select(band, vec3(0.66, 0.34, 0.14), r > 0.86);
        let shade = clamp(dot(colour, vec3(0.3, 0.59, 0.11)) * 2.4, 0.55, 1.4);
        colour = mix(colour, band * shade, bad * 0.9);
    }

    // Ores (`docs/design/caves-and-mountains.md`, shader only): specks in rock,
    // clustered in 2-unit cells, each kind below its depth and rarer the
    // richer: coal, iron, gold, diamond.
    let rock = stony + deep_share;
    if (rock > 0.1) {
        let cell = vec3<i32>(floor(world / 2.0));
        let h = f32(ihash(bitcast<u32>(cell.x) * 1597334673u ^ bitcast<u32>(cell.y) * 3812015801u ^ bitcast<u32>(cell.z) * 2798796415u) & 0xffffu) / 65535.0;
        var ore = vec3(-1.0);
        if (h < 0.1 && world.y < 160.0) {
            ore = vec3(0.03, 0.03, 0.035);
        } else if (h < 0.14 && world.y < 60.0) {
            ore = vec3(0.72, 0.36, 0.16);
        } else if (h < 0.152 && world.y < 0.0) {
            ore = vec3(0.95, 0.72, 0.12);
        } else if (h < 0.158 && world.y < -50.0) {
            ore = vec3(0.3, 0.9, 0.85);
        }
        if (ore.x >= 0.0) {
            // Specks on a finer lattice, kept off the cell's edge so a
            // cluster reads as one.
            let fine = vec3<i32>(floor(world / 0.33));
            let s = f32(ihash(bitcast<u32>(fine.x) * 2246822519u ^ bitcast<u32>(fine.y) * 3266489917u ^ bitcast<u32>(fine.z) * 668265263u) & 0xffffu) / 65535.0;
            let inner = 1.0 - smoothstep(1.1, 1.5, length(fract(world / 2.0) - 0.5) * 2.0);
            // Faded out far off, where a speck is under a pixel and the
            // clusters read as dirt on the rock.
            let far = 1.0 - smoothstep(50.0, 110.0, distance(world, view.world_position));
            let speck = step(0.5, s) * inner * smoothstep(0.1, 0.35, rock) * far;
            colour = mix(colour, ore, speck);
        }
    }

    pbr_input.material.base_color = vec4(colour, 1.0);
    // Lighting off (`render/light/mod.rs`): the texture's own colour.
    if ((pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u) {
        var plain: FragmentOutput;
        plain.color = main_pass_post_lighting_processing(pbr_input, pbr_input.material.base_color);
        return plain;
    }
    // Sky light dims the ambient and the sky fill, on Minecraft's curve (a
    // fifth less per level): caves go dark, overhangs dim. The sun is left
    // to the shadows.
    let sky = pow(0.8, 15.0 * (1.0 - clamp(in.uv.y, 0.0, 1.0)));
    pbr_input.diffuse_occlusion = vec3(sky);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    // Hemisphere fill, so faces away from the sun keep their shape.
    let hemi = mix(GROUND_FILL, SKY_FILL, n.y * 0.5 + 0.5);
    out.color = vec4(out.color.rgb + colour * hemi * HEMI * view.exposure * sky, out.color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
#endif
#endif
