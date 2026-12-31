//! Terrain materials: what a solid sample is made of.
//!
//! The material decides two things. **Shading**: rock is flat-shaded (its
//! triangles show as facets), the rest smooth. **Texture**: which
//! texture-array layers the terrain shader blends in.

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
    /// Dark, dense rock deep down (`docs/design/caves-and-mountains.md` §4).
    DeepStone = 5,
    Snow = 6,
    /// Cave floors, ravine bottoms.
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

    /// Whether the mesher emits this material's triangles flat-shaded
    /// (one copy of each vertex per triangle, with the face normal), so it
    /// reads as facets: rock. Others are smooth.
    pub fn flat_shaded(self) -> bool {
        matches!(self, Material::Stone | Material::DeepStone)
    }
}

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
