// The light `light.wesl` spread, written into the vertices of a chunk and its caps: sky light, less
// ambient occlusion, or torch light. By the rules of `atlas_mesh`, `sky.rs` and `occlusion.rs`.

import package::shaders::terrain::light::{LANE_WORDS, LEVELS, PART, PLANE, REACH, row};

@group(0) @binding(1) var<storage, read> lanes: array<i32>;
// `light.wesl`'s `scratch`, the vertex buffer (`relight.wesl`), and which mesh.
@group(0) @binding(4) var<storage, read> done: array<u32>;
@group(0) @binding(5) var<storage, read_write> vertices: array<u32>;
@group(0) @binding(6) var<uniform> mesh: Mesh;

struct Mesh {
    // Its first word, and how many vertices it has.
    first: u32,
    count: u32,
    // The lane's number, and which part of `scratch` it has.
    lane: u32,
    part: u32,
    // The axis across a cap's face; 3 for a chunk's ground.
    across: u32,
    // How strongly ambient occlusion takes the light.
    occlusion: f32,
    pad: vec2<u32>,
};

// Of the chunk's buffer.
fn is_solid(p: vec3<i32>) -> bool {
    let r = p + REACH;
    return ((done[mesh.part * PART + row(r.y, r.z) + u32(r.x >> 5u)] >> u32(r.x & 31)) & 1u) != 0u;
}

fn level_at(p: vec3<i32>) -> f32 {
    let at = mesh.part * PART + LEVELS + 2u * u32(p.y + 64 * p.z) + u32(p.x >> 5u);
    var level = 0u;
    for (var b = 0u; b < 4u; b++) {
        level |= ((done[at + b * PLANE] >> u32(p.x & 31)) & 1u) << b;
    }
    return f32(level);
}

// `atlas_mesh::sky::open_mean`.
fn mean_at(p: vec3<f32>) -> f32 {
    let at = clamp(p, vec3(0.0), vec3(62.0));
    let c = vec3<i32>(floor(at));
    let f = at - floor(at);
    var sum = 0.0;
    var all_ = 0.0;
    for (var i = 0; i < 8; i++) {
        let d = vec3(i & 1, (i >> 1u) & 1, i >> 2u);
        if !is_solid(c + d) {
            let w = mix(1.0 - f, f, vec3<f32>(d));
            let weight = max(w.x * w.y * w.z, 1e-4);
            sum += weight * level_at(c + d);
            all_ += weight;
        }
    }
    return select(0.0, sum / all_, all_ > 0.0);
}

// A corner of a cap's rock: as light as the lightest sample beside it in the face.
fn beside(p: vec3<f32>) -> f32 {
    let c = vec3<i32>(p);
    let u = select(vec3(1, 0, 0), vec3(0, 1, 0), mesh.across == 0u);
    let v = select(vec3(0, 0, 1), vec3(0, 1, 0), mesh.across == 2u);
    return max(max(level_at(c - u), level_at(c + u)), max(level_at(c - v), level_at(c + v)));
}

fn rock_at(p: vec3<i32>) -> f32 {
    return select(0.0, 1.0, is_solid(p));
}

// The way out of the rock at a sample, by the samples beside it.
fn outward(p: vec3<i32>) -> vec3<f32> {
    let x = vec3(1, 0, 0);
    let y = vec3(0, 1, 0);
    let z = vec3(0, 0, 1);
    return vec3(rock_at(p - x) - rock_at(p + x), rock_at(p - y) - rock_at(p + y), rock_at(p - z) - rock_at(p + z));
}

// The smooth normal where a cap meets the ground. A cap has its plane's, and the densities are
// not here: nearly the ground's.
fn cap_normal(p: vec3<f32>) -> vec3<f32> {
    let c = vec3<i32>(floor(p));
    let f = p - floor(p);
    let to = c + vec3<i32>(ceil(f));
    let n = mix(outward(c), outward(to), max(f.x, max(f.y, f.z)));
    return n * inverseSqrt(max(dot(n, n), 1e-8));
}

// The share of rock next to a vertex on the side of its normal (`atlas_mesh::occlusion::share`).
fn share(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let c = vec3<i32>(floor(p));
    let f = p - floor(p);
    var rock_ = 0.0;
    var all_ = 0.0;
    for (var i = 0; i < 64; i++) {
        let d = vec3(i & 3, (i >> 2u) & 3, i >> 4u) - 1;
        let from_ = vec3<f32>(d) - f;
        let w = max(vec3(2.0) - abs(from_), vec3(0.0));
        let counts = clamp(dot(n, from_), 0.0, 1.0) * w.x * w.y * w.z;
        if counts > 0.0 {
            all_ += counts;
            rock_ += counts * rock_at(c + d);
        }
    }
    return select(0.0, rock_ / all_, rock_ > 0.0);
}

@compute @workgroup_size(64)
fn apply(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= mesh.count {
        return;
    }
    let first = mesh.first + 6u * id.x;
    let p = bitcast<vec3<f32>>(vec3(vertices[first], vertices[first + 1u], vertices[first + 2u]));
    let is_corner = mesh.across < 3u && all(fract(p) == vec3(0.0));
    var level = 0.0;
    if is_corner {
        level = beside(p);
    } else {
        level = mean_at(p);
    }
    if lanes[mesh.lane * LANE_WORDS + 4u] == 1 {
        // The high half of the last byte; the low one is the sun's.
        vertices[first + 5u] = (vertices[first + 5u] & 0x0fffffffu) | (u32(floor(level + 0.5)) << 28u);
        return;
    }
    // 1 to 127, 1 for none, less what ambient occlusion takes.
    var steps = floor(clamp(level / 15.0, 0.0, 1.0) * 126.0 + 0.5);
    let word = vertices[first + 3u];
    if steps > 0.0 && mesh.occlusion > 0.0 && !is_corner {
        var n = vec3(f32(extractBits(i32(word), 0u, 8u)), f32(extractBits(i32(word), 8u, 8u)), f32(extractBits(i32(word), 16u, 8u))) / 127.0;
        if mesh.across < 3u {
            n = cap_normal(p);
        }
        steps = floor(steps * (1.0 - min(share(p, n) * mesh.occlusion, 0.65)) + 0.5);
    }
    let w = i32(steps) + 1;
    // Negative stays negative: a flat vertex.
    vertices[first + 3u] = (word & 0x00ffffffu) | (bitcast<u32>(select(w, -w, (word >> 31u) != 0u)) << 24u);
}
