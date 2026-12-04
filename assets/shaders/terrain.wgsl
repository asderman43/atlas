// Terrain: PBR lighting over a triplanar, height-blended mix of per-material
// textures.
//
// The vertex colour carries the material weights (r grass, g dirt, b sand,
// a stone), written by the mesher. Three things keep it from looking like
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
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::view,
}

@group(2) @binding(100) var textures: texture_2d_array<f32>;
@group(2) @binding(101) var textures_sampler: sampler;
@group(2) @binding(102) var<uniform> params: vec4<f32>;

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
    let i = floor(p);
    let f = fract(p);
    // Quintic, so the lattice doesn't show as creases.
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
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
}

// Triplanar: colour in rgb, height in a.
fn triplanar(layer: i32, p: vec3<f32>, w: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    var c = vec4(0.0);
    if (w.x > 0.01) { c += w.x * untiled(layer, vec2(p.z, -p.y), vec2(dx.z, -dx.y), vec2(dy.z, -dy.y)); }
    if (w.y > 0.01) { c += w.y * untiled(layer, p.xz, dx.xz, dy.xz); }
    if (w.z > 0.01) { c += w.z * untiled(layer, vec2(p.x, -p.y), vec2(dx.x, -dx.y), vec2(dy.x, -dy.y)); }
    return c;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let n = normalize(in.world_normal);
    let world = in.world_position.xyz;
    let p = world * params.x;
    // Derivatives up front, in uniform control flow.
    let dx = dpdx(p);
    let dy = dpdy(p);
    // Sharp projection weights: crisp seams, as hand-textured terrain has.
    var w = pow(abs(n), vec3(6.0));
    w = w / (w.x + w.y + w.z);

#ifdef VERTEX_COLORS
    var m = max(in.color, vec4(0.0));
#else
    var m = vec4(1.0, 0.0, 0.0, 0.0);
#endif
    m = m / max(m.r + m.g + m.b + m.a, 1e-4);

    // Broad noise, in world units, for slope thresholds and macro colour.
    let flat_p = world.xz + vec2(world.y * 0.37);
    let broad = fbm(flat_p * 0.11);
    let macro_n = fbm(flat_p * 0.031 + 7.0);

    // Grass gives way to dirt on steep ground, at a ragged line.
    let up = smoothstep(0.5, 0.72, n.y + 0.22 * (broad - 0.5));
    m = vec4(m.r * up, m.g + m.r * (1.0 - up), m.b, m.a);

    // Sample each material present; blend by height plus weight.
    var c: array<vec4<f32>, 4>;
    var h = vec4(-10.0);
    if (m.r > 0.01) { c[0] = triplanar(0, p, w, dx, dy); h.x = c[0].a + m.r; }
    if (m.g > 0.01) { c[1] = triplanar(1, p, w, dx, dy); h.y = c[1].a + m.g; }
    if (m.b > 0.01) { c[2] = triplanar(2, p, w, dx, dy); h.z = c[2].a + m.b; }
    if (m.a > 0.01) {
        let fine = triplanar(3, p * STONE_SCALE, w, dx * STONE_SCALE, dy * STONE_SCALE);
        let large = triplanar(3, p * STONE_LARGE + 41.0, w, dx * STONE_LARGE, dy * STONE_LARGE);
        // Height-blended, so where the scales meet one's slabs overlap the
        // other's instead of the two fading into a double image.
        let region = fbm(world.xz * 0.012 + vec2(world.y * 0.008, 51.0));
        let hf = fine.a + (1.0 - region);
        let hl = large.a + region;
        let wf = max(hf - max(hf, hl) + BLEND_DEPTH, 0.0);
        let wl = max(hl - max(hf, hl) + BLEND_DEPTH, 0.0);
        c[3] = (fine * wf + large * wl) / max(wf + wl, 1e-4);
        // Strata: bands a little lighter or warmer by height, wavering.
        let band = fract(world.y * 0.23 + 0.6 * fbm(world.xz * 0.05));
        let strata = mix(vec3(0.92, 0.9, 0.88), vec3(1.1, 1.05, 0.97), smoothstep(0.35, 0.45, band) * (1.0 - smoothstep(0.75, 0.85, band)));
        c[3] = vec4(c[3].rgb * strata * vec3(1.06, 1.01, 0.95), c[3].a);
        h.w = c[3].a + m.a;
    }
    let top = max(max(h.x, h.y), max(h.z, h.w)) - BLEND_DEPTH;
    let b = max(h - vec4(top), vec4(0.0));
    var colour = (c[0].rgb * b.x + c[1].rgb * b.y + c[2].rgb * b.z + c[3].rgb * b.w) / max(b.x + b.y + b.z + b.w, 1e-4);

    // Macro variation: patches a little lighter or darker; grass also
    // drifts between lush and dry.
    let grassy = b.x / max(b.x + b.y + b.z + b.w, 1e-4);
    colour *= 0.84 + 0.26 * macro_n + 0.1 * (broad - 0.5);
    let dry = smoothstep(0.55, 0.9, fbm(flat_p * 0.024 + 31.0)) * grassy;
    colour = mix(colour, colour * vec3(1.22, 1.08, 0.55), dry * 0.6);

    pbr_input.material.base_color = vec4(colour, 1.0);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    // Hemisphere fill, so faces away from the sun keep their shape.
    let hemi = mix(GROUND_FILL, SKY_FILL, n.y * 0.5 + 0.5);
    out.color = vec4(out.color.rgb + colour * hemi * HEMI * view.exposure, out.color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
