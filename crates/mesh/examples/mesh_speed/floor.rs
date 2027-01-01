//! What no mesher that makes these meshes can be faster than: every sample read once, every
//! byte of the mesh written once, and nothing else done.

use std::hint::black_box;

use atlas_mesh::{packed::Indexes, Packed};
use atlas_voxel::{Sample, VoxelBuffer, CHUNK};

/// All samples, 32 bytes at a time, into one number.
pub fn read(buffer: &VoxelBuffer) -> u64 {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has it.
        return unsafe { read_avx2(buffer.samples()) };
    }
    all(buffer.samples())
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn read_avx2(samples: &[Sample]) -> u64 {
    all(samples)
}

#[inline(always)]
fn all(samples: &[Sample]) -> u64 {
    samples.as_chunks::<CHUNK>().0.iter().fold([0u16; CHUNK], |mut a, s| {
        a.iter_mut().zip(s).for_each(|(a, s)| *a |= s.0);
        a
    })
    .iter()
    .fold(0, |a, b| a ^ *b as u64)
}

/// As many bytes as the mesh has, in as many pieces of new memory, all the same.
pub fn write(mesh: &Packed) {
    fn fill<T: Copy>(v: &[T]) {
        black_box(vec![v[0]; v.len()]);
    }
    fill(&mesh.positions);
    fill(&mesh.normals);
    fill(&mesh.weights[0]);
    fill(&mesh.weights[1]);
    match &mesh.indexes {
        Indexes::U16(i) => fill(i),
        Indexes::U32(i) => fill(i),
    }
}

pub fn bytes(mesh: &Packed) -> usize {
    24 * mesh.positions.len() + mesh.indexes.len() * if let Indexes::U16(_) = mesh.indexes { 2 } else { 4 }
}
