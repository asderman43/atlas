// The water tick on the GPU: `WaterSim::step` (sim.rs) over every room of
// the world at once, instead of only the active ones.
//
// Rooms are flat arrays; `col_start` gives each column's rooms (CSR). Three
// passes, each one thread per room (sources: one per source):
//
// 1. `sources`: a source tops up its room, up to its own cell.
// 2. `flow`: each room's outflow per side, from the state at the start of
//    the tick (Jacobi), with momentum. Whole units move through atomic
//    deltas, so water is conserved exactly. A move over a high sill feeds
//    the receiving room's waterfall.
// 3. `apply`: deltas land; edges drain; stuck films evaporate; waterfall
//    rates are smoothed.
//
// One waterfall per receiving room (the CPU keeps a list per column).

struct Params {
    dims_x: u32,
    dims_z: u32,
    rooms: u32,
    sources: u32,
    drain_edges: u32,
    evaporate_at: u32,
    // `WaterParams::edge_level`; unused: `Fall.edge_level` has it per column.
    edge_level: u32,
    // Rooms with floor 0 drain (`WaterParams::drain_floor`).
    drain_floor: u32,
}

struct Room {
    lo: u32,
    hi: u32,
    water: u32,
    col: u32,
    flux: vec4<f32>,
}

// This tick's feed (atomics, reset each tick), then what is shown: the
// last fed top and bottom, and the smoothed rate.
struct Fall {
    top: atomic<u32>,
    bottom: atomic<u32>,
    fed: atomic<u32>,
    rate: f32,
    shown_top: u32,
    shown_bottom: u32,
    // Units drained out of the window this tick (`sim.rs`'s `Drained`).
    drained: u32,
    // The room's column's edge level (`WaterSim::edge_level`).
    edge_level: u32,
}

// Room index, top limit (units), rate.
struct Source {
    room: u32,
    limit: u32,
    rate: u32,
    _pad: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> col_start: array<u32>;
@group(0) @binding(2) var<storage, read_write> rooms: array<Room>;
@group(0) @binding(3) var<storage, read_write> delta: array<atomic<i32>>;
@group(0) @binding(4) var<storage, read_write> moved: array<u32>;
@group(0) @binding(5) var<storage, read_write> falls: array<Fall>;
@group(0) @binding(6) var<storage, read> sources: array<Source>;

const FULL: u32 = 1024u;
const STIFFNESS: i32 = 16;
const DAMPING: f32 = 0.9;
const GAIN: f32 = 0.12;
const MIN_HEAD: i32 = 3;
const FALL_MIN: u32 = 512u;
const NONE: u32 = 0xffffffffu;

fn capacity(r: Room) -> u32 {
    return r.hi - r.lo;
}

fn surface(r: Room) -> u32 {
    return r.lo + min(r.water, capacity(r));
}

fn excess(r: Room) -> u32 {
    return r.water - min(r.water, capacity(r));
}

fn head(r: Room) -> i32 {
    return i32(surface(r)) + i32(excess(r)) * STIFFNESS;
}

fn feed_fall(room: u32, top: u32, bottom: u32, units: u32) {
    atomicMax(&falls[room].top, top);
    atomicMax(&falls[room].bottom, bottom);
    atomicAdd(&falls[room].fed, units);
}

@compute @workgroup_size(64)
fn add_sources(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.sources) {
        return;
    }
    let s = sources[gid.x];
    let r = rooms[s.room];
    let surf = surface(r);
    let added = min(s.rate, s.limit - min(s.limit, surf));
    if (added > 0u) {
        atomicAdd(&delta[s.room], i32(added));
        if (s.limit > surf + FALL_MIN) {
            feed_fall(s.room, s.limit, surf, added);
        }
    }
}

// Of column `n`'s rooms overlapping lo..hi, the one with the lowest head.
fn target_room(n: u32, lo: u32, hi: u32) -> u32 {
    var best = NONE;
    var best_head = 0;
    for (var k = col_start[n]; k < col_start[n + 1u]; k++) {
        let r = rooms[k];
        if (r.lo < hi && lo < r.hi) {
            let h = head(r);
            if (best == NONE || h < best_head) {
                best = k;
                best_head = h;
            }
        }
    }
    return best;
}

fn neighbour(col: u32, d: u32) -> u32 {
    let x = i32(col % params.dims_x);
    let z = i32(col / params.dims_x);
    var p = vec2(x, z);
    switch d {
        case 0u: { p.x += 1; }
        case 1u: { p.x -= 1; }
        case 2u: { p.y += 1; }
        default: { p.y -= 1; }
    }
    if (p.x < 0 || p.y < 0 || p.x >= i32(params.dims_x) || p.y >= i32(params.dims_z)) {
        return NONE;
    }
    return u32(p.x) + params.dims_x * u32(p.y);
}

@compute @workgroup_size(64)
fn flow(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= params.rooms) {
        return;
    }
    var room = rooms[i];
    if (room.water == 0u) {
        return;
    }
    let h = head(room);
    let surf = surface(room);
    let ex = excess(room);
    var out = vec4(0.0);
    var tgt = vec4<u32>(NONE);
    var fall_top = vec4<u32>(0u);
    var fall_bottom = vec4<u32>(0u);
    for (var d = 0u; d < 4u; d++) {
        let n = neighbour(room.col, d);
        if (n == NONE) {
            continue;
        }
        let b = target_room(n, room.lo, room.hi);
        if (b == NONE) {
            continue;
        }
        let other = rooms[b];
        let sill = max(room.lo, other.lo);
        let above_sill = surf - min(surf, sill) + ex;
        if (above_sill == 0u) {
            continue;
        }
        let diff = h - max(head(other), i32(sill));
        var push = 0.0;
        if (diff >= MIN_HEAD) {
            push = f32(diff) * GAIN;
        }
        let f = max(room.flux[d] * DAMPING + push, 0.0);
        out[d] = min(min(f, f32(max(diff, 0)) * 0.5 + 1.0), f32(above_sill));
        let other_surface = surface(other);
        tgt[d] = b;
        if (sill > other_surface + FALL_MIN) {
            fall_top[d] = sill;
            fall_bottom[d] = other_surface;
        }
    }
    let total = out.x + out.y + out.z + out.w;
    if (total > f32(room.water)) {
        out *= f32(room.water) / total;
    }
    var sent = 0u;
    for (var d = 0u; d < 4u; d++) {
        if (tgt[d] == NONE) {
            continue;
        }
        let units = u32(floor(out[d]));
        if (units > 0u) {
            sent += units;
            atomicAdd(&delta[tgt[d]], i32(units));
            if (fall_top[d] > 0u) {
                feed_fall(tgt[d], fall_top[d], fall_bottom[d], units);
            }
        }
    }
    if (sent > 0u) {
        atomicAdd(&delta[i], -i32(sent));
        moved[i] = 1u;
    }
    rooms[i].flux = out;
}

@compute @workgroup_size(64)
fn apply(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= params.rooms) {
        return;
    }
    var room = rooms[i];
    let d = atomicExchange(&delta[i], 0);
    var w = u32(max(i32(room.water) + d, 0));
    let x = room.col % params.dims_x;
    let z = room.col / params.dims_x;
    let edge = x == 0u || z == 0u || x + 1u == params.dims_x || z + 1u == params.dims_z;
    let stuck = d == 0 && moved[i] == 0u;
    let before = w;
    if (params.drain_edges != 0u && edge) {
        let level = falls[i].edge_level;
        w = min(w, select(0u, level - room.lo, level > room.lo));
    }
    if (params.drain_floor != 0u && room.lo == 0u) {
        w = 0u;
    }
    falls[i].drained = before - w;
    if (stuck && w <= params.evaporate_at) {
        w = 0u;
    }
    moved[i] = 0u;
    rooms[i].water = w;
    if (w == 0u) {
        rooms[i].flux = vec4(0.0);
    }
    // Waterfalls: smooth the rate toward this tick's feed.
    let fed = atomicExchange(&falls[i].fed, 0u);
    let top = atomicExchange(&falls[i].top, 0u);
    let bottom = atomicExchange(&falls[i].bottom, 0u);
    if (fed > 0u) {
        falls[i].shown_top = max(top, falls[i].shown_top * u32(falls[i].rate > 0.0));
        falls[i].shown_bottom = bottom;
    }
    let rate = 0.75 * falls[i].rate + 0.25 * f32(fed);
    if (rate >= 1.0) {
        falls[i].rate = rate;
    } else {
        falls[i].rate = 0.0;
        falls[i].shown_top = 0u;
        falls[i].shown_bottom = 0u;
    }
}
