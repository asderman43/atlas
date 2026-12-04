//! Terrain materials: what a solid sample is made of.
//!
//! The material decides two things. **Sharpness**: how the mesher places a
//! vertex. Smooth materials take the average of the cell's edge crossings
//! (surface nets), sharp ones solve a QEF that keeps ridges and corners (dual
//! contouring). **Texture**: which texture-array layers the terrain shader
//! blends in.

/// What a sample is made of. Stored in the high byte of a
/// [`Sample`](super::Sample).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Material {
    /// Nothing; the material of empty samples.
    #[default]
    Air = 0,
    Grass = 1,
    Dirt = 2,
    Sand = 3,
    Stone = 4,
}

impl Material {
    /// Every solid material, in id order.
    pub const SOLID: [Material; 4] = [Material::Grass, Material::Dirt, Material::Sand, Material::Stone];

    /// Unknown ids read as [`Material::Stone`], so corrupt data stays visible
    /// rather than vanishing.
    pub fn from_id(id: u8) -> Material {
        match id {
            0 => Material::Air,
            1 => Material::Grass,
            2 => Material::Dirt,
            3 => Material::Sand,
            _ => Material::Stone,
        }
    }

    /// Which of the four blend channels (the vertex colour's r, g, b, a) this
    /// material is painted into. Air has none.
    pub fn channel(self) -> Option<usize> {
        match self {
            Material::Air => None,
            m => Some(m as usize - 1),
        }
    }

    /// QEF regularisation: how strongly the vertex is pulled to the mass point
    /// of its crossings, relative to fitting their tangent planes.
    ///
    /// At [`SMOOTH_BIAS`] and above the vertex *is* the mass point and no QEF
    /// is solved (surface nets). Small values let the vertex move to the
    /// corner or ridge the tangent planes meet at (dual contouring). A cell
    /// whose crossings mix materials uses the geometric mean, so a grass lip
    /// on a rock ledge softens gradually instead of switching modes.
    pub fn sharpness_bias(self) -> f32 {
        match self {
            Material::Stone => 0.002,
            _ => SMOOTH_BIAS,
        }
    }
}

/// The bias of a smooth material. See [`Material::sharpness_bias`].
pub const SMOOTH_BIAS: f32 = 100.0;

/// Below this bias a vertex counts as sharp and is flat-shaded.
pub const SHARP_BELOW: f32 = 1.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for m in Material::SOLID {
            assert_eq!(Material::from_id(m as u8), m);
            assert!(m.channel().unwrap() < 4);
        }
        assert_eq!(Material::from_id(0), Material::Air);
    }
}
