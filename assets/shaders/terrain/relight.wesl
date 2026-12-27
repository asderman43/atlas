// Sun light written anew into the vertices of a chunk, or of a cap of it, after an edit
// (`render/relight/card.rs`; `docs/plans/graphics/lighting.md`). What a build works out on the
// CPU, by the same rules: the land's shadow (`atlas_world::land`) times the chunk's own rock
// (`atlas_mesh::sun`), edited rock beyond it (`land/edited.rs`), and what a build doesn't see: the
// natural rock of other chunks (`land/beyond.rs`). There a sweep of rows, here
// a march from each vertex; `render/relight/tests.rs` compares the two.
//
// One invocation a vertex, and a vertex's words are its own: no two write the same.

// The vertex buffer Bevy keeps many meshes in: six words a vertex (`atlas_mesh::packed`).
@group(0) @binding(0) var<storage, read_write> vertices: array<u32>;
// Chunks' solid samples: 64 rows of 64 rows of 64 bits each, along x, y, z.
@group(0) @binding(1) var<storage, read> solid: array<u32>;
// `C` of the jobs' footprints, 61 x 61 columns of 16 bits (`land::relight::packed`), and the shade
// that comes into chunks from others (`land::rim::Planes`).
@group(0) @binding(2) var<storage, read> land: array<u32>;
// Edited bricks: 16 rows of 16 rows of 16 bits, and where each is (`table.rs`).
@group(0) @binding(3) var<storage, read> bricks: array<u32>;
@group(0) @binding(4) var<storage, read> places: array<vec4<i32>>;
@group(0) @binding(5) var<uniform> job: Job;

// `card.rs` writes it, word for word.
struct Job {
    // World place of the chunk's sample 0, and how far apart its samples are.
    origin: vec3<i32>,
    step: i32,
    // The world box `lo..hi` of the edited rock that may shade it. Empty: none.
    rock_lo: vec3<i32>,
    // The mesh: its first word, and how many vertices it has.
    first: u32,
    rock_hi: vec3<i32>,
    count: u32,
    // Where in `solid` and in `land` its own start.
    solid: u32,
    land: u32,
    // The axis across a cap's face; 3 for a chunk's ground.
    across: u32,
    // Of `places`, a power of two less one.
    mask: u32,
    // Where in `land` the shade from other chunks is; NONE: there is none.
    beyond: u32,
    // 1: never lighter than it is.
    lowers: u32,
    pad: vec2<u32>,
};

// An edit's reach toward the sun, in world units along an axis (`land::EDIT_REACH`).
const REACH: i32 = 120;
// Dark this far under `C` (`land::SOFT`).
const SOFT: f32 = 3.0;
const COLUMNS: u32 = 61u;
const NONE: u32 = 0xffffffffu;
// Toward the sun, a sample a step (`atlas_world::sun::SUN`).
const SUN: vec3<i32> = vec3(-1, 1, 1);

fn is_solid(p: vec3<i32>) -> bool {
    let row = u32(p.y + 64 * p.z);
    return ((solid[job.solid + 2u * row + u32(p.x >> 5u)] >> u32(p.x & 31)) & 1u) != 0u;
}

fn column(x: u32, z: u32) -> f32 {
    let i = x + COLUMNS * z;
    return f32((land[job.land + i / 2u] >> (16u * (i & 1u))) & 0xffffu) / 64.0 - 256.0;
}

// How much of the sun the land lets past.
fn land_at(p: vec3<f32>) -> f32 {
    let at = clamp(p.xz - 2.0, vec2(0.0), vec2(f32(COLUMNS - 1u)));
    let low = min(floor(at), vec2(f32(COLUMNS - 2u)));
    let t = at - low;
    let c = vec2<u32>(low);
    let caster = mix(mix(column(c.x, c.y), column(c.x + 1u, c.y), t.x), mix(column(c.x, c.y + 1u), column(c.x + 1u, c.y + 1u), t.x), t.y);
    let y = f32(job.origin.y) + p.y * f32(job.step);
    return clamp((y - caster) / SOFT + 1.0, 0.0, 1.0);
}

// The bits of the edited brick `b`, or -1 (`table.rs`).
fn find(b: vec3<i32>) -> i32 {
    let v = bitcast<vec3<u32>>(b);
    var h = (v.x * 0x9E3779B1u) ^ (v.y * 0x85EBCA77u) ^ (v.z * 0xC2B2AE3Du);
    h = (h ^ (h >> 15u)) & job.mask;
    // Half the places are empty, so it ends early; never later than after all of them.
    for (var tried = 0u; tried <= job.mask; tried++) {
        let place = places[h];
        if place.w < 0 || all(place.xyz == b) {
            return place.w;
        }
        h = (h + 1u) & job.mask;
    }
    return -1;
}

// Whether rock in another chunk shades sample `e`, the last of the chunk on its way to the sun
// (`land::rim::place`).
fn is_shaded_by_others(e: vec3<i32>) -> bool {
    var at = vec3(0, e.z, e.y);
    if e.x > 0 {
        at = select(vec3(2, e.y, e.x), vec3(1, e.z, e.x), e.y == 63);
    }
    let word = job.beyond + u32(2 * (64 * at.x + at.y) + (at.z >> 5u));
    return ((land[word] >> u32(at.z & 31)) & 1u) != 0u;
}

// Whether the ray toward the sun from sample `q` of the chunk meets rock: the chunk's own as
// far as the chunk goes, then natural rock of others, then edited rock within an edit's reach.
fn is_dark(q: vec3<i32>) -> bool {
    let inside = min(q.x, min(63 - q.y, 63 - q.z));
    var p = q;
    for (var k = 0; k < inside; k++) {
        p += SUN;
        if is_solid(p) {
            return true;
        }
    }
    if job.beyond != NONE && is_shaded_by_others(p) {
        return true;
    }
    let start = job.origin + q * job.step;
    // The steps that lie in the box with all the edited rock.
    // A step is 1 or 2 units.
    let half = u32(job.step >> 1u);
    let near = max(start.x - job.rock_hi.x + 1, max(job.rock_lo.y - start.y, job.rock_lo.z - start.z));
    let far = min(start.x - job.rock_lo.x, min(job.rock_hi.y - 1 - start.y, job.rock_hi.z - 1 - start.z));
    var k = max(inside + 1, (max(near, 0) + job.step - 1) >> half);
    // (Rounded down for a far end before the start too, so that no step is left.)
    let last = min(REACH, far) >> half;
    while k <= last {
        let w = start + SUN * (k * job.step);
        let l = w & vec3(15);
        // Steps until the ray leaves the brick.
        let on = (min(l.x, min(15 - l.y, 15 - l.z)) >> half) + 1;
        let brick = find(w >> vec3(4u));
        if brick >= 0 {
            for (var i = 0; i < min(on, last - k + 1); i++) {
                let s = l + SUN * (i * job.step);
                let row = u32(s.y + 16 * s.z);
                if ((bricks[128u * u32(brick) + row / 2u] >> (16u * (row & 1u) + u32(s.x))) & 1u) != 0u {
                    return true;
                }
            }
        }
        k += on;
    }
    return false;
}

fn is_lit(q: vec3<i32>) -> bool {
    return !is_solid(q) && !is_dark(q);
}

fn corner(i: i32) -> vec3<i32> {
    return vec3(i & 1, (i >> 1u) & 1, i >> 2u);
}

// The share of the open corners of the vertex's cell that are in the sun, the nearer the more
// (`atlas_mesh::sky::open_mean`).
fn near_at(p: vec3<f32>) -> f32 {
    let at = clamp(p, vec3(0.0), vec3(62.0));
    let c = vec3<i32>(floor(at));
    let f = at - floor(at);
    var weights: array<f32, 8>;
    var all = 0.0;
    for (var i = 0; i < 8; i++) {
        let d = corner(i);
        let w = mix(1.0 - f, f, vec3<f32>(d));
        weights[i] = select(max(w.x * w.y * w.z, 1e-4), 0.0, is_solid(c + d));
        all += weights[i];
    }
    if all == 0.0 {
        return 0.0;
    }
    var lit = 0.0;
    for (var i = 0; i < 8; i++) {
        if weights[i] > 0.0 && is_lit(c + corner(i)) {
            lit += weights[i];
        }
    }
    return lit / all;
}

// A corner of a cap's rock, on a sample: lit if one beside it in the face is
// (`atlas_mesh::sun::Sun::beside`).
fn beside(p: vec3<f32>) -> f32 {
    let c = vec3<i32>(p);
    // Along the face. (Not by an index into a vector: DirectX's compiler then unrolls all.)
    let u = select(vec3(1, 0, 0), vec3(0, 1, 0), job.across == 0u);
    let v = select(vec3(0, 0, 1), vec3(0, 1, 0), job.across == 2u);
    return select(0.0, 1.0, is_lit(c - u) || is_lit(c + u) || is_lit(c - v) || is_lit(c + v));
}

@compute @workgroup_size(64)
fn relight(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= job.count {
        return;
    }
    let first = job.first + 6u * id.x;
    let p = bitcast<vec3<f32>>(vec3(vertices[first], vertices[first + 1u], vertices[first + 2u]));
    var s = land_at(p);
    if s > 0.0 {
        if job.across < 3u && all(fract(p) == vec3(0.0)) {
            s *= beside(p);
        } else {
            s *= near_at(p);
        }
    }
    // The low half of the last byte; the high one is torch light.
    let had = vertices[first + 5u];
    var steps = u32(floor(s * 15.0 + 0.5));
    if job.lowers == 1u {
        steps = min(steps, (had >> 24u) & 15u);
    }
    vertices[first + 5u] = (had & ~(15u << 24u)) | (steps << 24u);
}
