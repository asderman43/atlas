//! Hand-made fields for the demo and the tests. Density `> ISO` is solid.

use atlas_voxel::{density_from_distance, Material, Sample, VoxelBuffer, ISO, S_MAX};

/// A field from a signed distance function (positive inside, in samples).
pub fn from_sdf(size: usize, material: Material, sdf: impl Fn(Vec3f) -> f32) -> VoxelBuffer {
    VoxelBuffer::from_fn(size, |x, y, z| {
        let d = sdf([x as f32, y as f32, z as f32]);
        Sample::new(density_from_distance(d), material)
    })
}

pub type Vec3f = [f32; 3];

fn centre(size: usize) -> f32 {
    (size as f32 - 1.0) / 2.0
}

/// A ball of `radius` samples.
pub fn sphere(size: usize, radius: f32, material: Material) -> VoxelBuffer {
    let c = centre(size);
    from_sdf(size, material, |p| {
        let d = ((p[0] - c).powi(2) + (p[1] - c).powi(2) + (p[2] - c).powi(2)).sqrt();
        radius - d
    })
}

/// An axis-aligned box, half-extent `half` samples: flat faces, sharp edges.
/// Keep `half` fractional so no face lands on a sample.
pub fn box_sdf(size: usize, half: f32, material: Material) -> VoxelBuffer {
    let c = centre(size);
    from_sdf(size, material, |p| {
        let q = p.map(|v| (v - c).abs() - half);
        let outside = q.map(|v| v.max(0.0));
        let outside = (outside[0].powi(2) + outside[1].powi(2) + outside[2].powi(2)).sqrt();
        let inside = q[0].max(q[1]).max(q[2]).min(0.0);
        -(outside + inside)
    })
}

/// A box rotated 30° about y and 20° about x: edges and corners off the grid.
pub fn tilted_box(size: usize, half: f32, material: Material) -> VoxelBuffer {
    let c = centre(size);
    let (s1, c1) = 30f32.to_radians().sin_cos();
    let (s2, c2) = 20f32.to_radians().sin_cos();
    from_sdf(size, material, move |p| {
        let (x, y, z) = (p[0] - c, p[1] - c, p[2] - c);
        let (x, z) = (c1 * x - s1 * z, s1 * x + c1 * z);
        let (y, z) = (c2 * y - s2 * z, s2 * y + c2 * z);
        let q = [x, y, z].map(|v| v.abs() - half);
        let outside = q.map(|v| v.max(0.0));
        let outside = (outside[0].powi(2) + outside[1].powi(2) + outside[2].powi(2)).sqrt();
        let inside = q[0].max(q[1]).max(q[2]).min(0.0);
        -(outside + inside)
    })
}

/// Solid below `height`, air above: a flat floor.
pub fn floor(size: usize, height: f32, material: Material) -> VoxelBuffer {
    from_sdf(size, material, |p| height - p[1])
}

/// Rolling hills, solid below a sum of sines.
pub fn hills(size: usize, material: Material) -> VoxelBuffer {
    from_sdf(size, material, |p| {
        let h = size as f32 * 0.45 + 2.5 * (p[0] * 0.31).sin() + 1.7 * (p[2] * 0.23 + 1.0).cos()
            + 0.8 * ((p[0] + p[2]) * 0.57).sin();
        (h - p[1]) * 0.8
    })
}

/// Two solid samples touching only diagonally across a face, in a 4³ field:
/// the face-ambiguous case.
pub fn diagonal_pair() -> VoxelBuffer {
    let mut buffer = filled(4, Sample::new(ISO - 60, Material::Air));
    buffer.set(1, 1, 1, Sample::new(S_MAX, Material::Stone));
    buffer.set(2, 2, 1, Sample::new(S_MAX, Material::Stone));
    buffer
}

/// A deterministic pseudo-random field near the isolevel, with mixed
/// materials, for broad case coverage.
pub fn pseudo_random(size: usize, seed: u32) -> VoxelBuffer {
    let mut state = seed;
    VoxelBuffer::from_fn(size, |_, _, _| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let density = ISO as u32 - 100 + (state >> 16) % 201;
        let material = Material::SOLID[((state >> 8) % Material::SOLID.len() as u32) as usize];
        Sample::new(density as u8, material)
    })
}

/// A `size`³ buffer with every sample set to `value`.
pub fn filled(size: usize, value: Sample) -> VoxelBuffer {
    VoxelBuffer::from_samples(vec![value; size.pow(3)], size)
}
