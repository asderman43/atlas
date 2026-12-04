//! The quadric error function that places sharp vertices.
//!
//! Each edge crossing contributes a tangent plane: point `p` and normal `n`.
//! The vertex minimises
//!
//! ```text
//! E(x) = Σ (n·(x − p))²  +  λ·k·‖x − m‖²
//! ```
//!
//! where `m` is the mass point (mean of the `k` crossings) and `λ` the
//! material's sharpness bias. The second term is Lindstrom's regulariser: it
//! keeps the solve well-posed on flat or single-ridge patches, where the planes
//! alone leave the vertex free to slide, and with a large `λ` it collapses to
//! surface nets (`x = m`).
//!
//! Everything is solved relative to `m` in cell-local coordinates, never chunk
//! coordinates, so two chunks that see the same cell get bit-identical
//! results. Small eigenvalues of the plane matrix (below [`TRUNCATE`] of the
//! largest) are dropped, which is the SVD pseudo-inverse trick: along those
//! directions the planes say nothing reliable, and the vertex stays at `m`.

use bevy::math::{Mat3, Vec3};

/// Eigenvalues below this fraction of the largest are treated as zero.
pub const TRUNCATE: f32 = 0.1;

/// Accumulated planes for one vertex.
#[derive(Clone, Copy, Debug, Default)]
pub struct Qef {
    /// Σ n nᵀ, upper triangle: xx, xy, xz, yy, yz, zz.
    ata: [f32; 6],
    points: Vec3,
    count: u32,
    planes: [(Vec3, Vec3); 12],
}

impl Qef {
    pub fn add(&mut self, point: Vec3, normal: Vec3) {
        let n = normal;
        self.ata[0] += n.x * n.x;
        self.ata[1] += n.x * n.y;
        self.ata[2] += n.x * n.z;
        self.ata[3] += n.y * n.y;
        self.ata[4] += n.y * n.z;
        self.ata[5] += n.z * n.z;
        self.points += point;
        self.planes[self.count as usize] = (point, normal);
        self.count += 1;
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn mass_point(&self) -> Vec3 {
        self.points / self.count.max(1) as f32
    }

    /// Plane error of `x`: Σ (n·(x − p))².
    pub fn error(&self, x: Vec3) -> f32 {
        self.planes[..self.count as usize]
            .iter()
            .map(|&(p, n)| n.dot(x - p).powi(2))
            .sum()
    }

    /// The minimiser of `E` for bias `lambda`.
    pub fn solve(&self, lambda: f32) -> Vec3 {
        let m = self.mass_point();
        // Right-hand side relative to m: Σ n (n·(p − m)).
        let mut rhs = Vec3::ZERO;
        for &(p, n) in &self.planes[..self.count as usize] {
            rhs += n * n.dot(p - m);
        }
        let a = Mat3::from_cols_array(&[
            self.ata[0], self.ata[1], self.ata[2],
            self.ata[1], self.ata[3], self.ata[4],
            self.ata[2], self.ata[4], self.ata[5],
        ]);
        let (values, vectors) = symmetric_eigen(a);
        let max = values.max_element();
        if max <= 1e-6 {
            return m;
        }
        let reg = lambda * self.count as f32;
        let mut y = Vec3::ZERO;
        for i in 0..3 {
            let e = values[i];
            if e < TRUNCATE * max {
                continue;
            }
            let v = vectors.col(i);
            y += v * (v.dot(rhs) / (e + reg));
        }
        m + y
    }
}

/// Eigen-decomposition of a symmetric 3×3 matrix by cyclic Jacobi rotations.
/// Returns the eigenvalues and the matrix whose columns are the eigenvectors.
// Index loops: the rotation reads and writes rows and columns by number.
#[allow(clippy::needless_range_loop)]
pub fn symmetric_eigen(m: Mat3) -> (Vec3, Mat3) {
    let mut a = m.to_cols_array_2d(); // a[col][row]; symmetric, so it doesn't matter.
    let mut v = [[1.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    for _sweep in 0..8 {
        let off = a[0][1].abs() + a[0][2].abs() + a[1][2].abs();
        if off < 1e-9 {
            break;
        }
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            let apq = a[p][q];
            if apq.abs() < 1e-12 {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * apq);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            // A' = Jᵀ A J
            for k in 0..3 {
                let akp = a[k][p];
                let akq = a[k][q];
                a[k][p] = c * akp - s * akq;
                a[k][q] = s * akp + c * akq;
            }
            for k in 0..3 {
                let apk = a[p][k];
                let aqk = a[q][k];
                a[p][k] = c * apk - s * aqk;
                a[q][k] = s * apk + c * aqk;
            }
            for k in 0..3 {
                let vkp = v[p][k];
                let vkq = v[q][k];
                v[p][k] = c * vkp - s * vkq;
                v[q][k] = s * vkp + c * vkq;
            }
        }
    }

    (
        Vec3::new(a[0][0], a[1][1], a[2][2]),
        Mat3::from_cols_array_2d(&v),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigen_reconstructs_the_matrix() {
        let m = Mat3::from_cols_array(&[4.0, 1.0, 0.5, 1.0, 3.0, 0.2, 0.5, 0.2, 1.0]);
        let (vals, vecs) = symmetric_eigen(m);
        let rebuilt = vecs * Mat3::from_diagonal(vals) * vecs.transpose();
        for (a, b) in rebuilt.to_cols_array().iter().zip(m.to_cols_array()) {
            assert!((a - b).abs() < 1e-4, "{rebuilt:?} vs {m:?}");
        }
    }

    #[test]
    fn three_planes_meet_at_the_corner() {
        let mut q = Qef::default();
        let corner = Vec3::new(0.7, 0.6, 0.8);
        q.add(Vec3::new(0.7, 0.1, 0.2), Vec3::X);
        q.add(Vec3::new(0.3, 0.6, 0.1), Vec3::Y);
        q.add(Vec3::new(0.2, 0.3, 0.8), Vec3::Z);
        let x = q.solve(0.0);
        assert!((x - corner).length() < 1e-4, "{x}");
    }

    #[test]
    fn a_flat_patch_stays_at_the_mass_point_along_the_plane() {
        let mut q = Qef::default();
        q.add(Vec3::new(0.0, 0.5, 0.0), Vec3::Y);
        q.add(Vec3::new(1.0, 0.5, 0.0), Vec3::Y);
        q.add(Vec3::new(1.0, 0.5, 1.0), Vec3::Y);
        let x = q.solve(0.02);
        assert!((x - q.mass_point()).length() < 1e-5, "{x}");
    }

    #[test]
    fn a_large_bias_is_surface_nets() {
        let mut q = Qef::default();
        q.add(Vec3::new(0.7, 0.1, 0.2), Vec3::X);
        q.add(Vec3::new(0.3, 0.6, 0.1), Vec3::Y);
        q.add(Vec3::new(0.2, 0.3, 0.8), Vec3::Z);
        let x = q.solve(1e6);
        assert!((x - q.mass_point()).length() < 1e-4, "{x}");
    }
}
