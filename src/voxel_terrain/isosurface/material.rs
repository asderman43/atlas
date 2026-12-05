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
    /// Dark, dense rock deep down (`docs/caves-and-mountains.md` §4).
    DeepStone = 5,
    Snow = 6,
    /// Cave floors, ravine bottoms, sea beds.
    Gravel = 7,
    /// Green patches in caverns.
    Moss = 8,
}

/// Blend channels: one per solid material.
pub const CHANNELS: usize = 8;

impl Material {
    /// Every solid material, in id order.
    pub const SOLID: [Material; CHANNELS] = [
        Material::Grass,
        Material::Dirt,
        Material::Sand,
        Material::Stone,
        Material::DeepStone,
        Material::Snow,
        Material::Gravel,
        Material::Moss,
    ];

    /// Unknown ids read as [`Material::Stone`], so corrupt data stays visible
    /// rather than vanishing.
    pub fn from_id(id: u8) -> Material {
        match id {
            0 => Material::Air,
            1 => Material::Grass,
            2 => Material::Dirt,
            3 => Material::Sand,
            5 => Material::DeepStone,
            6 => Material::Snow,
            7 => Material::Gravel,
            8 => Material::Moss,
            _ => Material::Stone,
        }
    }

    /// Which of the [`CHANNELS`] blend channels this material is painted
    /// into (the packed vertex's two weight attributes). Air has none.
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
            Material::Stone | Material::DeepStone => 0.002,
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
            assert!(m.channel().unwrap() < CHANNELS);
        }
        assert_eq!(Material::from_id(0), Material::Air);
    }
}
