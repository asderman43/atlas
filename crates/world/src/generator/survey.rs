//! The ground at any places, as the game has it up close: for maps and counts of the world
//! (`crates/lab`), which ask for places far apart. A block's columns ([`WorldGen::columns`])
//! take the slope over their own step, so far apart they are smoother than the ground is.

use super::*;

/// The ground at a place.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    /// Its `rock` is the column's.
    pub shape: Shape,
    /// How much the height rises a unit, along x and z.
    pub rise: Vec2,
    /// What lies on top.
    pub top: Material,
}

impl WorldGen {
    /// The ground at the places `at`: that of [`Self::columns`] at step 1, where a place is a
    /// sample's.
    pub fn surfaces_at(&self, at: &[Vec2]) -> Vec<Surface> {
        const BESIDE: [Vec2; 5] = [Vec2::ZERO, Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y];
        let places: Vec<Vec2> = at.iter().flat_map(|p| BESIDE.map(|d| *p + d)).collect();
        let shapes = self.shapes_at(&places);
        let surface = |s: &[Shape; 5]| {
            let rise = Vec2::new(s[1].height - s[2].height, s[3].height - s[4].height) / 2.0;
            let (_, rock, top) = self.top(&s[0], rise.x, rise.y);
            Surface { shape: Shape { rock, ..s[0] }, rise, top }
        };
        shapes.as_chunks().0.iter().map(surface).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Snow, rock, sand, earth and grass: what is said to lie at a place is what a chunk has there.
    #[test]
    fn a_surface_is_that_of_the_chunk_there() {
        let curve = crate::generator::Curve::new(&[Vec2::new(-1.0, 0.0), Vec2::new(0.0, 0.05), Vec2::new(0.06, 0.95), Vec2::new(1.0, 1.0)]).unwrap();
        let walls = crate::generator::params::Layer { size: 110.0, height: 100.0, curve, rock: 1.0, ..crate::generator::params::Layer::new("walls") };
        let rocky = WorldGen::new(Params { layers: vec![walls], ..Params::default() });
        let mut seen = std::collections::HashSet::new();
        let mut crags = 0;
        for (gen, i) in [WorldGen::default(), rocky].iter().flat_map(|g| (0..400).map(move |i| (g, i))) {
            let origin = IVec2::new(i % 20 * 977 - 9000, i / 20 * 1013 - 9000);
            let columns = gen.columns(origin, 1, [4, 4]);
            let at: Vec<Vec2> = (0..16).map(|c| (origin + IVec2::new(c % 4, c / 4)).as_vec2()).collect();
            for (column, s) in columns.columns.iter().zip(gen.surfaces_at(&at)) {
                let scale = 1.0 / (1.0 + s.rise.length().powi(2)).sqrt();
                assert_eq!((column.height, column.top, column.scale, column.rock), (s.shape.height, s.top, scale, s.shape.rock), "near {origin}");
                crags += (s.shape.crag > 0.0 && s.shape.rock > 0.1) as u32;
                seen.insert(s.top);
            }
        }
        assert!(seen.len() >= 4 && crags > 100, "{seen:?}, {crags} craggy places");
    }
}
