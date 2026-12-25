//! The vertices of a chunk's cut edges, all at once: where each is, its normal, its material.
//! `vertices/eight.rs` does the same eight at a time where the processor can.

#[cfg(target_arch = "x86_64")]
mod eight;

use bevy_math::Vec3;

use atlas_voxel::VoxelBuffer;

use crate::{flying_edges::edge_vertex, packed, sky::FULL};

use super::{Vertices, FACE, FIRST, LAST, N, OWN, SHARP};

/// The parts of a [`Packed`](crate::Packed) that belong to vertices.
pub(super) struct Out {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[i8; 4]>,
    pub weights: [Vec<[u8; 4]>; 2],
    pub bounds: ([f32; 3], [f32; 3]),
}

/// All vertices, in order. Every one has light `light` (0 to [`FULL`]). Those with [`FACE`] are
/// flat, the others smooth. Fills `normals` and `packed` where [`OWN`] says so.
pub(super) fn vertices(buffer: &VoxelBuffer, light: u8, v: &mut Vertices, eight: bool) -> Out {
    let light = packed::light(light as f32 / FULL as f32);
    let total = v.total;
    // Eight are written at a time, past the end too; and there may be as many again.
    let sharp = v.uses[..total].iter().filter(|u| **u & (FACE | OWN) == FACE | OWN).count();
    let room = total + sharp + 8;
    let mut out = Out { positions: Vec::with_capacity(room), normals: Vec::with_capacity(room), weights: [Vec::with_capacity(room), Vec::with_capacity(room)], bounds: ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]) };
    if v.normals.len() < total + 8 {
        v.normals.resize(total + 8, [0.0; 4]);
        v.packed.resize(total + 8, [0; 4]);
    }
    #[cfg(target_arch = "x86_64")]
    if eight {
        // SAFETY: the processor can.
        unsafe { eight::fill(buffer, light, v, &mut out) };
        return out;
    }
    let _ = eight;
    plain(buffer, light, v, &mut out);
    out
}

fn plain(buffer: &VoxelBuffer, light: i8, v: &mut Vertices, out: &mut Out) {
    let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let axes: Vec<usize> = (FIRST..=LAST).flat_map(|z| v.runs(z).into_iter().enumerate().flat_map(|(axis, run)| run.map(move |_| axis))).collect();
    for (i, axis) in axes.into_iter().enumerate() {
        let e = v.edges[i] as usize;
        let vertex = edge_vertex(buffer, axis, [e % N, e / N % N, e / (N * N)]);
        debug_assert_eq!(vertex.sharp, v.uses[i] & SHARP != 0, "edge {e} along {axis}");
        (lo, hi) = (lo.min(vertex.position), hi.max(vertex.position));
        out.positions.push(vertex.position.to_array());
        v.normals[i] = vertex.normal.extend(0.0).to_array();
        v.packed[i] = packed::smooth(vertex.normal, light);
        out.normals.push(if v.uses[i] & FACE != 0 { [0, 0, 0, -light] } else { v.packed[i] });
        let [a, b, c, d, e, f, g, h] = vertex.weights.map(|w| (w * 255.0) as u8);
        out.weights[0].push([a, b, c, d]);
        out.weights[1].push([e, f, g, h]);
    }
    out.bounds = (lo.to_array(), hi.to_array());
}
