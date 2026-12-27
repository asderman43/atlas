// Sky light and torch light spread through the open samples round a chunk, over the borders of
// chunks; `light_apply.wesl` writes it into the vertices (`render/relight/spread.rs`;
// `docs/plans/graphics/lighting.md`, "Light across chunk borders, and torches").
//
// The region is the chunk's buffer and 16 samples more on each side, 96 a side, a bit a sample.
// `gather` brings its rock together, from the chunks' own bits; `seed` sets what has full light;
// `spread`, once a step, gives it to the open samples next to it, a level less for each unit.
// Several chunks at once, a lane each. By the rules of `atlas_mesh::sky`, whose light a build has
// where none of this is needed.

// Chunks' solid samples, as `relight.wesl` has them.
@group(0) @binding(0) var<storage, read> solid: array<u32>;
// Per lane `LANE_WORDS`, then the torches of all (`spread.rs`, `Lane`).
@group(0) @binding(1) var<storage, read> lanes: array<i32>;
@group(0) @binding(2) var<storage, read_write> scratch: array<u32>;
@group(0) @binding(3) var<uniform> stage: Step;

struct Step {
    // Which of the steps this is, and the number of the first lane.
    k: u32,
    first: u32,
    pad: vec2<u32>,
};

// `spread.rs` has the same.
const LANE_WORDS: u32 = 1236u;
const SOURCES: u32 = 16u;
const HEIGHTS: u32 = 272u;
const SKY: u32 = 948u;
const LATTICE: i32 = 26;

// A lane's part of `scratch`: rock, light as of the last step and of this one (`x / 32 + 3 (y +
// 96 z)`), then four bits of level for the chunk's buffer (`x / 32 + 2 (y + 64 z)`).
const REGION: u32 = 27648u;
const LEVELS: u32 = 82944u;
const PLANE: u32 = 8192u;
const PART: u32 = 115712u;
const SIDE: i32 = 96;
const REACH: i32 = 16;

fn row(y: i32, z: i32) -> u32 {
    return 3u * u32(y + SIDE * z);
}

// Bits `from` to `to` of a word.
fn bits(from_: i32, to: i32) -> u32 {
    return (0xffffffffu << u32(from_)) & (0xffffffffu >> u32(31 - to));
}

// 32 samples of a chunk's row from `x` on, as far as it has them.
fn stretch(chunk: u32, x: i32, y: i32, z: i32) -> u32 {
    let at = chunk + 2u * u32(y + 64 * z);
    let w = x >> 5u;
    let shift = u32(x & 31);
    var low = 0u;
    if w >= 0 && w < 2 {
        low = solid[at + u32(w)];
    }
    if shift == 0u {
        return low;
    }
    var high = 0u;
    if w >= -1 && w < 1 {
        high = solid[at + u32(w + 1)];
    }
    return (low >> shift) | (high << (32u - shift));
}

// `atlas_world::around::Heights::solid`.
fn under_ground(lane: u32, p: vec3<i32>) -> bool {
    let apart = lanes[lane + 10u];
    let at = p.xz - vec2(lanes[lane + 8u], lanes[lane + 9u]);
    let c = at / apart;
    let t = at - c * apart;
    let u = apart - t;
    let i = lane + HEIGHTS + u32(c.x + LATTICE * c.y);
    let l = u32(LATTICE);
    let sum = (lanes[i] * u.x + lanes[i + 1u] * t.x) * u.y + (lanes[i + l] * u.x + lanes[i + l + 1u] * t.x) * t.y;
    return p.y * 16 * apart * apart <= sum;
}

// The rock among 32 samples of the region from `q` on (in the chunk's samples), of which `mask`
// lie in the half chunk whose samples `source` says where to find.
fn rock(lane: u32, source: u32, q: vec3<i32>, mask: u32) -> u32 {
    let code = lanes[source + 3u];
    // Air, and rock.
    if code == -2 {
        return 0u;
    }
    if code == -3 {
        return mask;
    }
    let origin = vec3(lanes[lane], lanes[lane + 1u], lanes[lane + 2u]);
    let apart = lanes[lane + 3u];
    let from_ = vec3(lanes[source], lanes[source + 1u], lanes[source + 2u]);
    let p = origin + q * apart;
    let level = u32(code & 1);
    let chunk = u32(code >> 1u) * 8192u;
    if code >= 0 && (1 << level) == apart {
        let b = (p - from_) >> vec3(level);
        return stretch(chunk, b.x, b.y, b.z) & mask;
    }
    var out = 0u;
    for (var i = 0u; i < 32u; i++) {
        if ((mask >> i) & 1u) == 0u {
            continue;
        }
        let s = p + vec3(i32(i) * apart, 0, 0);
        var is_rock = false;
        if code < 0 {
            is_rock = under_ground(lane, s);
        } else {
            let b = (s - from_) >> vec3(level);
            is_rock = ((solid[chunk + 2u * u32(b.y + 64 * b.z) + u32(b.x >> 5u)] >> u32(b.x & 31)) & 1u) != 0u;
        }
        out |= select(0u, 1u, is_rock) << i;
    }
    return out;
}

@compute @workgroup_size(8, 8, 1)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let lane = (stage.first + id.z) * LANE_WORDS;
    let q = vec3<i32>(id) - REACH;
    let half = (q + 28) / 30;
    let own = q.x >= 0 && q.x < 64 && q.y >= 0 && q.y < 64;
    let to = id.z * PART + row(i32(id.x), i32(id.y));
    for (var w = 0; w < 3; w++) {
        let x = 32 * w - REACH;
        var out = 0u;
        for (var h = (x + 28) / 30; h <= (x + 59) / 30; h++) {
            let mask = bits(max(30 * h - 28 - x, 0), min(30 * h + 1 - x, 31));
            out |= rock(lane, lane + SOURCES + 4u * u32(h + 4 * (half.x + 4 * half.y)), vec3(x, q.x, q.y), mask);
        }
        if own {
            // Its own samples, the aprons too: its mesh was made of them.
            let mask = bits(max(-x, 0), min(63 - x, 31));
            out = (out & ~mask) | stretch(u32(lanes[lane + 7u]) * 8192u, x, q.x, q.y);
        }
        scratch[to + u32(w)] = out;
    }
}

fn is_open(part: u32, r: vec3<i32>) -> bool {
    if any(r < vec3(0)) || any(r >= vec3(SIDE)) {
        return false;
    }
    return ((scratch[part + row(r.y, r.z) + u32(r.x >> 5u)] >> u32(r.x & 31)) & 1u) == 0u;
}

fn any_open(part: u32, r: vec3<i32>) -> bool {
    for (var i = 0; i < 8; i++) {
        if is_open(part, r + vec3(i & 1, (i >> 1u) & 1, i >> 2u)) {
            return true;
        }
    }
    return false;
}

// What of row (y, z) torches light in full: the open corners of the cell a flame is in; if that is
// all rock (coarse samples have the ground otherwise), of one just under or over it.
fn torches(lane: u32, part: u32, y: i32, z: i32) -> vec3<u32> {
    var lit = vec3(0u);
    let from_ = u32(lanes[lane + 5u]);
    for (var t = 0u; t < u32(lanes[lane + 6u]); t++) {
        let at = from_ + 3u * t;
        var r = vec3(lanes[at], lanes[at + 1u], lanes[at + 2u]) + REACH;
        if z < r.z || z > r.z + 1 || abs(y - r.y) > 3 {
            continue;
        }
        for (var tried = 1; tried < 5 && !any_open(part, r); tried++) {
            // One down, one up, two down, two up from where it was.
            r.y += select(-tried, tried, (tried & 1) == 0);
        }
        if y < r.y || y > r.y + 1 {
            continue;
        }
        for (var x = r.x; x < r.x + 2; x++) {
            if is_open(part, vec3(x, y, z)) {
                let bit = 1u << u32(x & 31);
                let w = x >> 5u;
                lit |= vec3(select(0u, bit, w == 0), select(0u, bit, w == 1), select(0u, bit, w == 2));
            }
        }
    }
    return lit;
}

// The chunk's buffer of a row of the region.
fn inner(r: vec3<u32>) -> vec2<u32> {
    return vec2((r.x >> 16u) | (r.y << 16u), (r.y >> 16u) | (r.z << 16u));
}

@compute @workgroup_size(32, 1, 1)
fn seed(@builtin(global_invocation_id) id: vec3<u32>) {
    let lane = (stage.first + id.z) * LANE_WORDS;
    let part = id.z * PART;
    let z = i32(id.x);
    let sky = lane + SKY + 3u * id.x;
    let is_torch = lanes[lane + 4u] == 1;
    var lit = vec3<u32>(vec3(lanes[sky], lanes[sky + 1u], lanes[sky + 2u]));
    for (var y = SIDE - 1; y >= 0; y--) {
        let at = part + row(y, z);
        if is_torch {
            lit = torches(lane, part, y, z);
        } else {
            lit &= ~vec3(scratch[at], scratch[at + 1u], scratch[at + 2u]);
        }
        scratch[at + REGION] = lit.x;
        scratch[at + REGION + 1u] = lit.y;
        scratch[at + REGION + 2u] = lit.z;
        if y >= REACH && y < REACH + 64 && z >= REACH && z < REACH + 64 {
            // Full light is all four bits.
            let own = inner(lit);
            let level = part + LEVELS + 2u * u32(y - REACH + 64 * (z - REACH));
            for (var b = 0u; b < 4u; b++) {
                scratch[level + b * PLANE] = own.x;
                scratch[level + b * PLANE + 1u] = own.y;
            }
        }
    }
}

fn light(from_: u32, y: i32, z: i32) -> vec3<u32> {
    if y < 0 || y >= SIDE || z < 0 || z >= SIDE {
        return vec3(0u);
    }
    let at = from_ + row(y, z);
    return vec3(scratch[at], scratch[at + 1u], scratch[at + 2u]);
}

@compute @workgroup_size(8, 8, 1)
fn spread(@builtin(global_invocation_id) id: vec3<u32>) {
    let lane = (stage.first + id.z) * LANE_WORDS;
    let part = id.z * PART;
    let y = i32(id.x);
    let z = i32(id.y);
    // Too far from the chunk for the steps left.
    let away = max(max(REACH - y, y - REACH - 63), max(REACH - z, z - REACH - 63));
    let level = 15 - lanes[lane + 11u] * (i32(stage.k) + 1);
    if away > 13 - i32(stage.k) || level <= 0 {
        return;
    }
    let from_ = part + REGION * (1u + (stage.k & 1u));
    let to = part + REGION * (2u - (stage.k & 1u)) + row(y, z);
    let at = part + row(y, z);
    let had = light(from_, y, z);
    let along = (had << vec3(1u)) | (had >> vec3(1u)) | vec3(had.y << 31u, (had.x >> 31u) | (had.z << 31u), had.y >> 31u);
    let near = along | light(from_, y - 1, z) | light(from_, y + 1, z) | light(from_, y, z - 1) | light(from_, y, z + 1);
    let got = near & ~had & ~vec3(scratch[at], scratch[at + 1u], scratch[at + 2u]);
    let now = had | got;
    scratch[to] = now.x;
    scratch[to + 1u] = now.y;
    scratch[to + 2u] = now.z;
    if away <= 0 {
        let own = inner(got);
        let levels = part + LEVELS + 2u * u32(y - REACH + 64 * (z - REACH));
        for (var b = 0u; b < 4u; b++) {
            if ((u32(level) >> b) & 1u) != 0u {
                scratch[levels + b * PLANE] |= own.x;
                scratch[levels + b * PLANE + 1u] |= own.y;
            }
        }
    }
}
