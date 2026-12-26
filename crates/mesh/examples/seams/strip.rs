//! Transvoxel's transition cells at zero width, made the way the mesher goes: rows of bits, a
//! count first, one allocation, each vertex once by its edge. (Research only: `docs/research/seam-alternative.md`.)
//!
//! Its tables take it that both sides agree on the samples they share. A cell where they don't
//! is cut as today's patch does (`transition::patch`).

use std::sync::OnceLock;

use atlas_mesh::{packed::Indexes, transition::{patch, plane_axes, Sheet}, transvoxel::cell, Packed};
use atlas_voxel::{crossing_t, Sample, APRON};
use bevy_math::{Vec2, Vec3};

/// Where a triangle's corner is: whether on the coarse side; its edge's line and direction (0
/// along u); its first sample within the cell.
#[derive(Clone, Copy, Default)]
struct Corner {
    coarse: bool,
    line: u8,
    across: bool,
    u: u8,
}

#[derive(Clone, Copy)]
struct Case {
    corners: [Corner; 36],
    count: u8,
}

fn cases() -> &'static [Case; 512] {
    static CASES: OnceLock<Box<[Case; 512]>> = OnceLock::new();
    CASES.get_or_init(|| {
        Box::new(std::array::from_fn(|natural| {
            // Bit `i` of the natural number: fine sample `i` is solid.
            let case = cell::case_code(std::array::from_fn(|i| natural >> i & 1 == 0));
            let corners: Vec<Corner> = cell::vertices(case).map(|e| {
                let ((u, v, coarse), (u2, _, _)) = (cell::position(e.0 as usize), cell::position(e.1 as usize));
                Corner { coarse, line: if coarse { v / 2 } else { v }, across: u == u2, u }
            }).collect();
            let mut out = Case { corners: [Corner::default(); 36], count: 0 };
            for i in cell::triangles(case).flatten() {
                out.corners[out.count as usize] = corners[i];
                out.count += 1;
            }
            out
        }))
    })
}

#[derive(Clone, Copy, Default)]
struct Line {
    along: u64,
    across: u64,
    first: u32,
}

fn before(bits: u64, u: usize) -> u32 {
    (bits & ((1 << u) - 1)).count_ones()
}

fn each(mut bits: u64, mut f: impl FnMut(usize)) {
    while bits != 0 {
        f(bits.trailing_zeros() as usize);
        bits &= bits - 1;
    }
}

fn rows(sheet: &Sheet, apart: usize) -> [u64; 61] {
    let mut rows = [0; 61];
    for (row, line) in rows.iter_mut().zip(sheet.samples.chunks_exact(sheet.n)) {
        *row = line.iter().enumerate().fold(0, |b, (u, s)| b | (s.is_solid() as u64) << (apart * u));
    }
    rows
}

const EVEN: u64 = 0x5555_5555_5555_5555;

/// The strip, and how many of its cells the tables couldn't do.
pub fn strip(fine: &Sheet, coarse: &Sheet, face: usize) -> Option<(Packed, usize)> {
    let cases = cases();
    let (f, c) = (rows(fine, 1), rows(coarse, 2));
    let (n, m) = (fine.n, coarse.n);
    let all = (u64::MAX >> (64 - n + 1)) & EVEN;
    let (mut lines, mut far) = ([Line::default(); 61], [Line::default(); 31]);
    let mut total = 0;
    for v in 0..n {
        let across = if v + 1 < n { f[v] ^ f[v + 1] } else { 0 };
        lines[v] = Line { along: (f[v] ^ f[v] >> 1) & u64::MAX >> (65 - n), across, first: total };
        total += lines[v].along.count_ones() + lines[v].across.count_ones();
    }
    for v in 0..m {
        let across = if v + 1 < m { c[v] ^ c[v + 1] } else { 0 };
        far[v] = Line { along: (c[v] ^ c[v] >> 2) & all, across, first: total };
        total += far[v].along.count_ones() + far[v].across.count_ones();
    }
    let number = |u: usize, j: usize| {
        let of = |v: usize| (f[v] >> u & 7) as usize;
        of(2 * j) | of(2 * j + 1) << 3 | of(2 * j + 2) << 6
    };
    let (mut indexes, mut cut, mut odd, mut odds) = (0, [0; 30], [0; 30], 0);
    for j in 0..m - 1 {
        let r = &f[2 * j..][..3];
        let differ = |v: usize| { let d = (f[2 * v] ^ c[v]) & EVEN; d | d >> 2 };
        odd[j] = (differ(j) | differ(j + 1)) & all;
        let (every, some) = (r[0] & r[1] & r[2], r[0] | r[1] | r[2]);
        cut[j] = !(every & every >> 1 & every >> 2) & (some | some >> 1 | some >> 2) & all & !odd[j];
        each(cut[j], |u| indexes += cases[number(u, j)].count as usize);
        odds += odd[j].count_ones() as usize;
    }
    if indexes == 0 && odds == 0 {
        return None;
    }
    let (axis, [au, av]) = (face / 2, plane_axes(face / 2));
    let plane = if face.is_multiple_of(2) { APRON } else { APRON + n - 1 } as f32;
    let place = |u: f32, v: f32| {
        let mut p = Vec3::splat(plane);
        (p[au], p[av]) = (u + APRON as f32, v + APRON as f32);
        let _ = axis;
        p
    };
    let total = total as usize;
    let mut out = Packed { positions: Vec::with_capacity(total), normals: Vec::with_capacity(total), weights: [Vec::with_capacity(total), Vec::with_capacity(total)], indexes: Indexes::U16(Vec::new()), bounds: (Vec3::INFINITY, Vec3::NEG_INFINITY) };
    let mut push = |p: Vec3, s: Sample| {
        out.bounds = (out.bounds.0.min(p), out.bounds.1.max(p));
        out.positions.push(p.to_array());
        out.normals.push([0, 0, 0, -127]);
        let mut w = [[0; 4]; 2];
        if let Some(c) = s.material().channel() {
            w[c / 4][c % 4] = 255;
        }
        out.weights[0].push(w[0]);
        out.weights[1].push(w[1]);
    };
    let mut line = |sheet: &Sheet, l: &Line, v: usize, scale: usize| {
        each(l.along, |u| {
            let (a, b) = (sheet.get(u / scale, v), sheet.get(u / scale + 1, v));
            push(place(u as f32 + scale as f32 * crossing_t(a.density(), b.density()), (scale * v) as f32), if a.is_solid() { a } else { b });
        });
        each(l.across, |u| {
            let (a, b) = (sheet.get(u / scale, v), sheet.get(u / scale, v + 1));
            push(place(u as f32, scale as f32 * (v as f32 + crossing_t(a.density(), b.density()))), if a.is_solid() { a } else { b });
        });
    };
    (0..n).for_each(|v| line(fine, &lines[v], v, 1));
    (0..m).for_each(|v| line(coarse, &far[v], v, 2));
    let mut index: Vec<u16> = Vec::with_capacity(indexes);
    let flip = face.is_multiple_of(2);
    for j in 0..m - 1 {
        each(cut[j], |u| {
            let case = &cases[number(u, j)];
            for k in 0..case.count as usize {
                let c = case.corners[if flip { k - k % 3 + 2 - k % 3 } else { k }];
                let l = if c.coarse { &far[j + c.line as usize] } else { &lines[2 * j + c.line as usize] };
                let at = u + c.u as usize;
                index.push((l.first + if c.across { l.along.count_ones() + before(l.across, at) } else { before(l.along, at) }) as u16);
            }
        });
        each(odd[j], |u| {
            // As today: cut out piece by piece.
            let part = |s: &Sheet, u: usize, v: usize, n: usize| Sheet { n, samples: (0..n * n).map(|i| s.get(u + i % n, v + i / n)).collect() };
            for piece in patch(&part(fine, u, 2 * j, 3), &part(coarse, u / 2, j, 2)) {
                let first = out.positions.len() as u16;
                for p in piece.corners.iter() {
                    let p: Vec2 = *p + Vec2::new(u as f32, (2 * j) as f32);
                    out.positions.push(place(p.x, p.y).to_array());
                    out.normals.push([0, 0, 0, -127]);
                    out.weights[0].push([255, 0, 0, 0]);
                    out.weights[1].push([0; 4]);
                }
                for k in 1..piece.corners.len() as u16 - 1 {
                    let t = [first, first + k, first + k + 1];
                    index.extend(if piece.fine_solid == flip { [t[0], t[2], t[1]] } else { t });
                }
            }
        });
    }
    out.indexes = Indexes::U16(index);
    Some((out, odds))
}
