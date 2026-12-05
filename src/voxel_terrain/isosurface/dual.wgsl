// Dual marching cubes on the GPU: the same algorithm as `dual.rs`, line for
// line where it matters. Read that file's docs for the why.
//
// Two passes over one chunk buffer:
//
// - `place`, one thread per cell: the cell's patch vertices, written to
//   `patch_verts` at a slot taken from an atomic counter; the cell's first
//   slot (plus one, 0 = none) goes to `cell_first`.
// - `quads`, one thread per owned grid edge and axis: the edge's quad, split
//   along the better diagonal. Smooth corners index `patch_verts`; sharp
//   corners are copied once per triangle into `flat_verts`, with the face
//   normal, and indexed with bit 31 set. The CPU compacts the result.
//
// Output order is whatever the atomics give, so it differs from the CPU
// mesher's; the triangles and vertices are the same.

struct Params {
    // Samples per axis.
    size: u32,
    snap: u32,
    patch_cap: u32,
    flat_cap: u32,
    index_cap: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
    // Owned edge bases, [lo, hi) per axis.
    owned_lo: vec4<u32>,
    owned_hi: vec4<u32>,
    // Sharpness bias per material id (ids past 8 read as stone).
    bias: array<vec4<f32>, 3>,
}

// Position (w: 1 if sharp), normal, weights (channels 0–3, 4–7).
struct Vert {
    p: vec4<f32>,
    n: vec4<f32>,
    w: vec4<f32>,
    w2: vec4<f32>,
}

@group(0) @binding(0) var<uniform> params: Params;
// Two u16 samples per word: density in the low byte, material in the high.
@group(0) @binding(1) var<storage, read> samples: array<u32>;
// PATCHES (256 × 13: count, then 12 edge patches), EDGE_VERTEX_INDICES
// (12 × 2), EDGE_FROM_CORNER (8 × 3).
@group(0) @binding(2) var<storage, read> tables: array<u32>;
// Patch verts, flat verts, indices, overflow.
@group(0) @binding(3) var<storage, read_write> counters: array<atomic<u32>, 4>;
@group(0) @binding(4) var<storage, read_write> cell_first: array<u32>;
@group(0) @binding(5) var<storage, read_write> patch_verts: array<Vert>;
@group(0) @binding(6) var<storage, read_write> flat_verts: array<Vert>;
@group(0) @binding(7) var<storage, read_write> indices: array<u32>;

const ISO: u32 = 127u;
const CROSSING: f32 = 127.5;
const NO_PATCH: u32 = 255u;
const SMOOTH_BIAS: f32 = 100.0;
const SHARP_BELOW: f32 = 1.0;
const TRUNCATE: f32 = 0.1;
const FLAT: u32 = 0x80000000u;

const EDGE_VERTEX: u32 = 256u * 13u;
const EDGE_FROM_CORNER: u32 = EDGE_VERTEX + 24u;

// a / b, correctly rounded (nearly always): WGSL's division may be off by
// a couple of ulps, which would move a crossing at exactly a snap boundary
// into the next slot, unlike the CPU. One FMA correction step fixes it.
fn div(a: f32, b: f32) -> f32 {
    let q = a / b;
    let r = fma(-q, b, a);
    return fma(r, 1.0 / b, q);
}

fn div3(a: vec3<f32>, b: f32) -> vec3<f32> {
    return vec3(div(a.x, b), div(a.y, b), div(a.z, b));
}

// sqrt, corrected the same way.
fn sqrt_cr(x: f32) -> f32 {
    let r = sqrt(x);
    if (r <= 0.0) {
        return r;
    }
    return r + div(fma(-r, r, x), 2.0 * r);
}

fn sample(p: vec3<u32>) -> u32 {
    let n = params.size;
    let i = p.x + n * (p.y + n * p.z);
    return (samples[i >> 1u] >> ((i & 1u) * 16u)) & 0xffffu;
}

fn density(s: u32) -> u32 {
    return s & 0xffu;
}

fn is_solid(s: u32) -> bool {
    return density(s) > ISO;
}

fn corner_offset(i: u32) -> vec3<u32> {
    return vec3(i & 1u, (i >> 1u) & 1u, (i >> 2u) & 1u);
}

fn case_index(cell: vec3<u32>) -> u32 {
    var mc_case = 0u;
    for (var i = 0u; i < 8u; i++) {
        if (!is_solid(sample(cell + corner_offset(i)))) {
            mc_case |= 1u << i;
        }
    }
    return mc_case;
}

fn edge_patch(mc_case: u32, e: u32) -> u32 {
    return tables[mc_case * 13u + 1u + e];
}

fn crossing_t(d0: u32, d1: u32) -> f32 {
    return div(CROSSING - f32(d0), f32(d1) - f32(d0));
}

fn density_at(p: vec3<u32>) -> f32 {
    return f32(density(sample(p)));
}

// Central differences, one-sided on the buffer's faces.
fn gradient(p: vec3<u32>) -> vec3<f32> {
    let n = params.size;
    var g: vec3<f32>;
    for (var a = 0u; a < 3u; a++) {
        let c = p[a];
        let lo = select(c - 1u, 0u, c == 0u);
        let hi = min(c + 1u, n - 1u);
        var pl = p;
        pl[a] = lo;
        var ph = p;
        ph[a] = hi;
        g[a] = (density_at(ph) - density_at(pl)) / f32(max(hi - lo, 1u));
    }
    return g;
}

// glam's `try_normalize`: None (here, `fallback`) for a zero or non-finite
// length.
fn normalize_or(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l = sqrt_cr(v.x * v.x + v.y * v.y + v.z * v.z);
    let inv = div(1.0, l);
    if (l > 0.0 && l < 3.0e38) {
        return v * inv;
    }
    return fallback;
}

// Material ids past the last read as stone (4), as `Material::from_id`.
fn material_id(material: u32) -> u32 {
    return select(4u, material, material <= 8u);
}

fn material_bias(material: u32) -> f32 {
    let id = material_id(material);
    return params.bias[id / 4u][id % 4u];
}

fn snap_local(v: f32, slots: u32) -> f32 {
    let s = f32(slots);
    return (clamp(floor(v * s), 0.0, s - 1.0) + 0.5) / s;
}

// Per-cell scratch, indexed by edge.
var<private> e_point: array<vec3<f32>, 12>;
var<private> e_normal: array<vec3<f32>, 12>;
var<private> e_patch: array<u32, 12>;

fn plane_error(p: u32, x: vec3<f32>) -> f32 {
    var err = 0.0;
    for (var e = 0u; e < 12u; e++) {
        if (e_patch[e] == p) {
            let d = dot(e_normal[e], x - e_point[e]);
            err += d * d;
        }
    }
    return err;
}

// Cyclic Jacobi, as `qef::symmetric_eigen`. `a[col][row]`.
var<private> ja: array<array<f32, 3>, 3>;
var<private> jv: array<array<f32, 3>, 3>;

fn jacobi() {
    jv = array<array<f32, 3>, 3>(array(1.0, 0.0, 0.0), array(0.0, 1.0, 0.0), array(0.0, 0.0, 1.0));
    for (var sweep = 0; sweep < 8; sweep++) {
        let off = abs(ja[0][1]) + abs(ja[0][2]) + abs(ja[1][2]);
        if (off < 1e-9) {
            break;
        }
        for (var r = 0u; r < 3u; r++) {
            let p = select(select(1u, 0u, r < 2u), 0u, r == 0u);
            let q = select(2u, 1u, r == 0u);
            let apq = ja[p][q];
            if (abs(apq) < 1e-12) {
                continue;
            }
            let theta = div(ja[q][q] - ja[p][p], 2.0 * apq);
            var t = div(select(-1.0, 1.0, theta >= 0.0), abs(theta) + sqrt_cr(theta * theta + 1.0));
            if (theta == 0.0) {
                t = 1.0;
            }
            let c = div(1.0, sqrt_cr(t * t + 1.0));
            let s = t * c;
            for (var k = 0u; k < 3u; k++) {
                let akp = ja[k][p];
                let akq = ja[k][q];
                ja[k][p] = c * akp - s * akq;
                ja[k][q] = s * akp + c * akq;
            }
            for (var k = 0u; k < 3u; k++) {
                let apk = ja[p][k];
                let aqk = ja[q][k];
                ja[p][k] = c * apk - s * aqk;
                ja[q][k] = s * apk + c * aqk;
            }
            for (var k = 0u; k < 3u; k++) {
                let vkp = jv[p][k];
                let vkq = jv[q][k];
                jv[p][k] = c * vkp - s * vkq;
                jv[q][k] = s * vkp + c * vkq;
            }
        }
    }
}

// The QEF minimiser for patch `p`, as `Qef::solve`.
fn solve(p: u32, m: vec3<f32>, count: f32, lambda: f32) -> vec3<f32> {
    var rhs = vec3(0.0);
    var ata: array<f32, 6>;
    for (var e = 0u; e < 12u; e++) {
        if (e_patch[e] == p) {
            let n = e_normal[e];
            rhs += n * dot(n, e_point[e] - m);
            ata[0] += n.x * n.x;
            ata[1] += n.x * n.y;
            ata[2] += n.x * n.z;
            ata[3] += n.y * n.y;
            ata[4] += n.y * n.z;
            ata[5] += n.z * n.z;
        }
    }
    ja = array<array<f32, 3>, 3>(
        array(ata[0], ata[1], ata[2]),
        array(ata[1], ata[3], ata[4]),
        array(ata[2], ata[4], ata[5]),
    );
    jacobi();
    let values = vec3(ja[0][0], ja[1][1], ja[2][2]);
    let mx = max(values.x, max(values.y, values.z));
    if (mx <= 1e-6) {
        return m;
    }
    let reg = lambda * count;
    var y = vec3(0.0);
    for (var i = 0u; i < 3u; i++) {
        let ev = values[i];
        if (ev < TRUNCATE * mx) {
            continue;
        }
        let v = vec3(jv[i][0], jv[i][1], jv[i][2]);
        y += v * div(dot(v, rhs), ev + reg);
    }
    return m + y;
}

fn cell_count() -> u32 {
    return params.size - 1u;
}

fn cell_index(c: vec3<u32>) -> u32 {
    let n = cell_count();
    return c.x + n * (c.y + n * c.z);
}

@compute @workgroup_size(4, 4, 4)
fn place(@builtin(global_invocation_id) gid: vec3<u32>) {
    let cells = cell_count();
    // Cells any owned edge can touch: [lo - 1, hi).
    let lo = vec3(params.owned_lo.xyz) - min(vec3(params.owned_lo.xyz), vec3(1u));
    let hi = min(params.owned_hi.xyz, vec3(cells));
    let cell = lo + gid;
    if (any(cell >= hi)) {
        return;
    }
    let mc_case = case_index(cell);
    let count = tables[mc_case * 13u];
    if (count == 0u) {
        return;
    }

    var normals: array<vec3<f32>, 4>;
    var points: array<vec3<f32>, 4>;
    var weights: array<vec4<f32>, 4>;
    var weights2: array<vec4<f32>, 4>;
    var log_bias: array<f32, 4>;
    var counts: array<f32, 4>;

    for (var e = 0u; e < 12u; e++) {
        let p = edge_patch(mc_case, e);
        e_patch[e] = p;
        if (p == NO_PATCH) {
            continue;
        }
        let a = tables[EDGE_VERTEX + 2u * e];
        let b = tables[EDGE_VERTEX + 2u * e + 1u];
        let sa = sample(cell + corner_offset(a));
        let sb = sample(cell + corner_offset(b));
        let t = crossing_t(density(sa), density(sb));
        let pa = vec3<f32>(corner_offset(a));
        let pb = vec3<f32>(corner_offset(b));
        let point = pa + t * (pb - pa);

        let solid_end = select(b, a, is_solid(sa));
        let empty_end = a + b - solid_end;
        let fallback = vec3<f32>(corner_offset(empty_end)) - vec3<f32>(corner_offset(solid_end));
        let normal = normalize_or(-gradient(cell + corner_offset(empty_end)), fallback);
        let material = (select(sb, sa, is_solid(sa)) >> 8u) & 0xffu;

        e_point[e] = point;
        e_normal[e] = normal;
        points[p] += point;
        counts[p] += 1.0;
        normals[p] += normal;
        if (material >= 1u) {
            let ch = material_id(material) - 1u;
            if (ch < 4u) {
                weights[p][ch] += 1.0;
            } else {
                weights2[p][ch - 4u] += 1.0;
            }
        }
        log_bias[p] += log(material_bias(material));
    }

    let first = atomicAdd(&counters[0], count);
    if (first + count > params.patch_cap) {
        atomicStore(&counters[3], 1u);
        return;
    }
    cell_first[cell_index(cell)] = first + 1u;

    let origin = vec3<f32>(cell);
    for (var p = 0u; p < count; p++) {
        let k = counts[p];
        let bias = exp(log_bias[p] / k);
        let mass = div3(points[p], max(k, 1.0));
        var local = mass;
        if (bias < SMOOTH_BIAS * 0.999) {
            let x = clamp(solve(p, mass, k, bias), vec3(0.0), vec3(1.0));
            if (plane_error(p, x) <= plane_error(p, mass)) {
                local = x;
            }
        }
        if (params.snap > 0u) {
            local = vec3(snap_local(local.x, params.snap), snap_local(local.y, params.snap), snap_local(local.z, params.snap));
        }
        let w = weights[p];
        let w2 = weights2[p];
        let total = w.x + w.y + w.z + w.w + w2.x + w2.y + w2.z + w2.w;
        var v: Vert;
        v.p = vec4(origin + local, select(0.0, 1.0, bias < SHARP_BELOW));
        v.n = vec4(normalize_or(normals[p], vec3(0.0, 1.0, 0.0)), 0.0);
        v.w = w / max(total, 1.0);
        v.w2 = w2 / max(total, 1.0);
        patch_verts[first + p] = v;
    }
}

fn vert_index(q: vec3<u32>, a: u32, b: u32, c: u32, db: u32, dc: u32) -> u32 {
    var cell = q;
    cell[b] -= db;
    cell[c] -= dc;
    let first = cell_first[cell_index(cell)];
    let local_corner = (db << b) | (dc << c);
    let edge = tables[EDGE_FROM_CORNER + local_corner * 3u + a];
    let pt = edge_patch(case_index(cell), edge);
    if (first == 0u || pt == NO_PATCH) {
        return 0xffffffffu;
    }
    return first - 1u + pt;
}

// Unit normal of triangle (i, j, k), or zero when degenerate.
fn tri_normal(p0: vec3<f32>, p1: vec3<f32>, p2: vec3<f32>) -> vec3<f32> {
    return normalize_or(cross(p1 - p0, p2 - p0), vec3(0.0));
}

fn emit(quad_in: array<u32, 4>, tri: vec3<u32>, dir: vec3<f32>) {
    var quad = quad_in;
    let v0 = patch_verts[quad[tri.x]];
    let v1 = patch_verts[quad[tri.y]];
    let v2 = patch_verts[quad[tri.z]];
    let p0 = v0.p.xyz;
    let p1 = v1.p.xyz;
    let p2 = v2.p.xyz;
    // Two corners snapped onto one point: drop it (see `dual.rs`).
    if (all(p0 == p1) || all(p1 == p2) || all(p2 == p0)) {
        return;
    }
    let face = normalize_or(cross(p1 - p0, p2 - p0), dir);
    let at = atomicAdd(&counters[2], 3u);
    if (at + 3u > params.index_cap) {
        atomicStore(&counters[3], 1u);
        return;
    }
    var vs = array<Vert, 3>(v0, v1, v2);
    var ids = array<u32, 3>(quad[tri.x], quad[tri.y], quad[tri.z]);
    for (var i = 0u; i < 3u; i++) {
        var index = ids[i];
        if (vs[i].p.w > 0.5) {
            let f = atomicAdd(&counters[1], 1u);
            if (f >= params.flat_cap) {
                atomicStore(&counters[3], 1u);
                return;
            }
            var v = vs[i];
            v.n = vec4(face, 0.0);
            flat_verts[f] = v;
            index = f | FLAT;
        }
        indices[at + i] = index;
    }
}

@compute @workgroup_size(4, 4, 4)
fn quads(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = params.size;
    let box_lo = params.owned_lo.xyz;
    let box_hi = min(params.owned_hi.xyz, vec3(n - 1u));
    let extent = box_hi - min(box_lo, box_hi);
    if (extent.z == 0u) {
        return;
    }
    let a = gid.z / extent.z;
    if (a >= 3u) {
        return;
    }
    let q = box_lo + vec3(gid.x, gid.y, gid.z % extent.z);
    if (any(q >= box_hi)) {
        return;
    }
    let b = (a + 1u) % 3u;
    let c = (a + 2u) % 3u;
    // Across the edge, both cells on each side must exist.
    if (q[b] < 1u || q[c] < 1u) {
        return;
    }
    var e = q;
    e[a] += 1u;
    let s0 = is_solid(sample(q));
    if (s0 == is_solid(sample(e))) {
        return;
    }

    // Counter-clockwise seen from +a: (−,−), (+,−), (+,+), (−,+).
    var quad = array<u32, 4>(
        vert_index(q, a, b, c, 1u, 1u),
        vert_index(q, a, b, c, 0u, 1u),
        vert_index(q, a, b, c, 0u, 0u),
        vert_index(q, a, b, c, 1u, 0u),
    );
    for (var i = 0u; i < 4u; i++) {
        if (quad[i] == 0xffffffffu) {
            return;
        }
    }
    var dir = vec3(0.0);
    dir[a] = 1.0;
    if (!s0) {
        quad = array<u32, 4>(quad[3], quad[2], quad[1], quad[0]);
        dir = -dir;
    }

    let p = array<vec3<f32>, 4>(
        patch_verts[quad[0]].p.xyz,
        patch_verts[quad[1]].p.xyz,
        patch_verts[quad[2]].p.xyz,
        patch_verts[quad[3]].p.xyz,
    );
    // Split 0: (0,1,2), (0,2,3). Split 1: (0,1,3), (1,2,3).
    let na0 = tri_normal(p[0], p[1], p[2]);
    let na1 = tri_normal(p[0], p[2], p[3]);
    let nb0 = tri_normal(p[0], p[1], p[3]);
    let nb1 = tri_normal(p[1], p[2], p[3]);

    var va = true;
    var fa = 1.0;
    var sa = 1.0;
    if (any(na0 != vec3(0.0))) { let f = dot(na0, dir); va = va && f > 0.0; fa = min(fa, f); }
    if (any(na1 != vec3(0.0))) { let f = dot(na1, dir); va = va && f > 0.0; fa = min(fa, f); }
    if (any(na0 != vec3(0.0)) && any(na1 != vec3(0.0))) { sa = dot(na0, na1); }
    var vb = true;
    var fb = 1.0;
    var sb = 1.0;
    if (any(nb0 != vec3(0.0))) { let f = dot(nb0, dir); vb = vb && f > 0.0; fb = min(fb, f); }
    if (any(nb1 != vec3(0.0))) { let f = dot(nb1, dir); vb = vb && f > 0.0; fb = min(fb, f); }
    if (any(nb0 != vec3(0.0)) && any(nb1 != vec3(0.0))) { sb = dot(nb0, nb1); }

    var pick = 0u;
    if (va && vb) {
        pick = select(0u, 1u, sb > sa);
    } else if (va) {
        pick = 0u;
    } else if (vb) {
        pick = 1u;
    } else {
        pick = select(0u, 1u, fb > fa);
    }
    if (pick == 0u) {
        emit(quad, vec3(0u, 1u, 2u), dir);
        emit(quad, vec3(0u, 2u, 3u), dir);
    } else {
        emit(quad, vec3(0u, 1u, 3u), dir);
        emit(quad, vec3(1u, 2u, 3u), dir);
    }
}
