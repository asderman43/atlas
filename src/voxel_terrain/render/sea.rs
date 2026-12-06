//! The sea beyond the window: a flat sheet at [`SEA_LEVEL`] with a hole
//! where the simulated water is, shaded by `sea.wgsl` in the near water's
//! colours (`docs/world-and-lod.md`, "Far water"). Highland lakes get a
//! sheet each ([`lake_mesh`]) at their level, in the same look, cut where
//! the window's box holds them (`SeaUniform::hole_min`/`hole_max`).

use bevy::{
    asset::RenderAssetUsages,
    pbr::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_resource::{AsBindGroup, ShaderRef},
        view::NoFrustumCulling,
    },
};

use crate::voxel_terrain::world::{
    generator::{Lake, LAKE_RIM, SEA_LEVEL},
    rivers::{River, MAX_FALL},
};

pub use uniform::SeaUniform;

// The ShaderType derive emits a size-check function nothing calls.
#[allow(dead_code)]
mod uniform {
    use bevy::{math::Vec4, render::render_resource::ShaderType};

    /// Uniforms for `sea.wgsl`, colours in linear RGB.
    #[derive(Clone, Copy, Debug, ShaderType)]
    pub struct SeaUniform {
        /// Direction towards the sun.
        pub sun: Vec4,
        pub fog_colour: Vec4,
        /// Fog start and end distance.
        pub fog: Vec4,
        /// A world box (xyz) where the sheet isn't drawn: the window's,
        /// whose water is simulated. Empty (min = max) for none.
        pub hole_min: Vec4,
        pub hole_max: Vec4,
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct SeaMaterial {
    #[uniform(0)]
    pub uniform: SeaUniform,
}

impl Material for SeaMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/sea.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
}

/// How far the sheet reaches from the window, every way: beyond anywhere
/// the camera can see from.
const REACH: f32 = 60_000.0;

/// The sheet: four rectangles around the window's `0..window` in x and z.
pub fn sea_mesh(window: Vec2) -> Mesh {
    let (lo, hi) = (-REACH, REACH);
    let rects = [
        // Below z = 0, full width; above z = window, full width; then the
        // two sides between.
        (Vec2::new(lo, lo), Vec2::new(hi, 0.0)),
        (Vec2::new(lo, window.y), Vec2::new(hi, hi)),
        (Vec2::new(lo, 0.0), Vec2::new(0.0, window.y)),
        (Vec2::new(window.x, 0.0), Vec2::new(hi, window.y)),
    ];
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for (a, b) in rects {
        let base = positions.len() as u32;
        for p in [Vec2::new(a.x, a.y), Vec2::new(b.x, a.y), Vec2::new(b.x, b.y), Vec2::new(a.x, b.y)] {
            positions.push([p.x, SEA_LEVEL, p.y]);
        }
        // Counter-clockwise seen from above.
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_indices(Indices::U32(indices))
}

/// The sea sheet. Its hole is the window's box: move it with the window
/// ([`Transform`] at the window's origin).
#[derive(Component)]
pub struct Sea;

/// The sea's two meshes: with the window's hole, and whole (for a window
/// in a band above sea level, which holds no sea).
#[derive(Resource)]
pub struct SeaMeshes {
    pub holed: Handle<Mesh>,
    pub whole: Handle<Mesh>,
}

/// The material of the sea, and the lakes' (whose hole is the window's box).
#[derive(Resource)]
pub struct SeaMaterials {
    pub sea: Handle<SeaMaterial>,
    pub lakes: Handle<SeaMaterial>,
}

/// Lake sheet grid spacing, in samples: the far sim's column width, and its
/// grid is the world's, so a drained lake's sheet leaves out exactly the far
/// columns drawn below it.
const LAKE_GRID: f32 = crate::voxel_terrain::water::far::STEP as f32;

/// A sheet over `lake`'s water, in samples from its centre at its level
/// (`y` 0): the grid quads all of whose corners are inside its rim, less a
/// margin. That covers its water (which stops at
/// [`LAKE_SHORE`](crate::voxel_terrain::world::generator::LAKE_SHORE)) and stays
/// under the rim, at least a sample above the level out to [`LAKE_RIM`].
///
/// The grid is aligned to the world's (multiples of [`LAKE_GRID`]).
/// `dry(p)`: whether the lake's water has gone from the quad whose centre
/// is world point `p` (its rim dug through outside the window): it is left
/// out, and the water left there is drawn as it is (far or parked water).
pub fn lake_mesh(lake: &Lake, seed: u32, dry: impl Fn(Vec2) -> bool) -> Mesh {
    let half = lake.radius * lake.stretch * (LAKE_RIM + 0.4);
    let n = (half / LAKE_GRID).ceil() as i32;
    let side = (2 * n + 1) as usize;
    let offset = (lake.centre / LAKE_GRID).round() * LAKE_GRID - lake.centre;
    let at = |i: i32, k: i32| offset + Vec2::new(i as f32, k as f32) * LAKE_GRID;
    let inside: Vec<bool> = (-n..=n)
        .flat_map(|k| (-n..=n).map(move |i| (i, k)))
        .map(|(i, k)| lake.distance(lake.centre + at(i, k), seed) < LAKE_RIM - 0.08)
        .collect();
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut index = vec![u32::MAX; side * side];
    let mut vertex = |j: usize, positions: &mut Vec<[f32; 3]>| {
        if index[j] == u32::MAX {
            let p = at(j as i32 % side as i32 - n, j as i32 / side as i32 - n);
            index[j] = positions.len() as u32;
            positions.push([p.x, 0.0, p.y]);
        }
        index[j]
    };
    for k in 0..side - 1 {
        for i in 0..side - 1 {
            let c = [i + side * k, i + 1 + side * k, i + 1 + side * (k + 1), i + side * (k + 1)];
            let wet = !dry(lake.centre + at(i as i32 - n, k as i32 - n) + LAKE_GRID / 2.0);
            if wet && c.iter().all(|&j| inside[j]) {
                let [a, b, c, d] = c.map(|j| vertex(j, &mut positions));
                indices.extend_from_slice(&[a, c, b, a, d, c]);
            }
        }
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_indices(Indices::U32(indices))
}

/// A sheet over a river, in world samples: the unit grid cells the river
/// wets, those with a corner whose ground is under the river's level there,
/// which is the rule the window's water floods by, so the sheet lies where
/// the traced water would. (Cells within a fixed share of the half-width
/// of the river's line missed the carved channel where it strays from the
/// line: the sheet hung over one bank and left the other's wet sand bare.)
/// One grid, so where the river winds back on itself through a pond the
/// sheet never overlaps itself. Each corner takes the level and flow of the
/// lowest channel it is in (else of the nearest stretch), shared by the
/// cells round it, so the sheet is continuous; a dry corner sits just
/// under its ground, so the sheet runs on into the bank and the ground cuts
/// the shore, as at a lake. A cell whose wet corners span more than [`RIVER_STEP`] (a
/// waterfall, a step into a lower stretch) is a flat step of its own. The
/// UVs carry the flow, in world units a second, downstream: the shader
/// moves its ripples along it.
///
/// `water` is the generator's river level at a point
/// ([`WorldGen::river_carve`](crate::voxel_terrain::world::generator::WorldGen)),
/// `ground` the ground's height there.
pub fn river_mesh(river: &River, water: impl Fn(Vec2) -> Option<f32>, ground: impl Fn(Vec2) -> f32) -> Mesh {
    use std::collections::HashMap;
    let pts = &river.points;
    // Per corner: the lowest level of the channels it is in (the carving
    // cuts to the lowest floor where they overlap), else the nearest
    // stretch's; as (in a channel, distance, level, flow).
    let mut corners: HashMap<IVec2, (bool, f32, f32, Vec2)> = HashMap::new();
    let better = |v: (bool, f32, f32, Vec2), e: (bool, f32, f32, Vec2)| match (v.0, e.0) {
        (true, false) => true,
        (true, true) => v.2 < e.2,
        (false, false) => v.1 < e.1,
        (false, true) => false,
    };
    for s in 0..pts.len().saturating_sub(1) {
        let (a, b) = (pts[s], pts[s + 1]);
        let ab = b.p - a.p;
        let len = ab.length().max(1e-3);
        // Faster where it falls; a waterfall's drop doesn't count.
        let fall = (a.level - b.level).clamp(0.0, 2.0 * MAX_FALL) / len.max(1.0);
        let flow = ab / len * (RIVER_FLOW + 6.0 * fall);
        let reach = a.width.max(b.width) + RIVER_REACH + 1.0;
        let lo = (a.p.min(b.p) - reach).floor().as_ivec2();
        let hi = (a.p.max(b.p) + reach).ceil().as_ivec2();
        for z in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let c = IVec2::new(x, z);
                let q = c.as_vec2();
                let t = ((q - a.p).dot(ab) / (len * len)).clamp(0.0, 1.0);
                let w = a.width + (b.width - a.width) * t;
                let d = (a.p + ab * t - q).length();
                if d < w + RIVER_REACH + 1.0 {
                    let v = (d < w, d, a.level + (b.level - a.level) * t, flow);
                    let e = corners.entry(c).or_insert(v);
                    if better(v, *e) {
                        *e = v;
                    }
                }
            }
        }
    }
    // Per corner: (level, wet).
    let at: HashMap<IVec2, (f32, bool)> = corners
        .iter()
        .map(|(&k, &(inside, _, level, _))| {
            let q = k.as_vec2();
            let h = ground(q);
            // Wet where the carving holds water over the ground (where it
            // gives no level, only inside the river's width: a stretch's
            // level carried out past its channel stood over lower ground
            // downstream). A dry corner goes under its ground, so the bank
            // cuts the shore there whatever level the nearest stretch has.
            let (level, wet) = match water(q) {
                Some(l) => (l, h < l),
                None => (level, inside && h < level),
            };
            (k, if wet { (level, true) } else { (level.min(h - 0.3), false) })
        })
        .collect();
    let mut cells: Vec<IVec2> = corners
        .keys()
        .copied()
        .filter(|&c| {
            let ks = [c, c + IVec2::X, c + IVec2::ONE, c + IVec2::Y];
            ks.iter().all(|k| at.contains_key(k)) && ks.iter().any(|k| at[k].1)
        })
        .collect();
    cells.sort_by_key(|c| (c.y, c.x));
    let mut index: HashMap<IVec2, u32> = HashMap::new();
    let (mut positions, mut flows, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for c in cells {
        let ks = [c, c + IVec2::X, c + IVec2::ONE, c + IVec2::Y];
        let wet: Vec<f32> = ks.iter().filter(|k| at[*k].1).map(|k| at[k].0).collect();
        let (lo, hi) = wet.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &l| (lo.min(l), hi.max(l)));
        // The carving's level steps down a stretch at a time (up to
        // [`MAX_FALL`]): such a cell slopes, a rapid, since flat steps of
        // their own opened cracks to their neighbours all down a river. A
        // cell spanning more is a waterfall or a step into a lower stretch;
        // a slant there showed as a sheet standing on edge, so it is a flat
        // step of its own at its wet corners' mean.
        if hi - lo > RIVER_STEP {
            let level = wet.iter().sum::<f32>() / wet.len() as f32;
            let quad = ks.map(|k| {
                positions.push([k.x as f32, level, k.y as f32]);
                flows.push(corners[&k].3.to_array());
                positions.len() as u32 - 1
            });
            indices.extend_from_slice(&[quad[0], quad[2], quad[1], quad[0], quad[3], quad[2]]);
            continue;
        }
        let quad = ks.map(|k| {
            *index.entry(k).or_insert_with(|| {
                positions.push([k.x as f32, at[&k].0, k.y as f32]);
                flows.push(corners[&k].3.to_array());
                positions.len() as u32 - 1
            })
        });
        // Wound up: x then z is counter-clockwise seen from above.
        indices.extend_from_slice(&[quad[0], quad[2], quad[1], quad[0], quad[3], quad[2]]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, flows)
        .with_inserted_indices(Indices::U32(indices))
}

/// A river sheet cell whose wet corners span more than this is a flat
/// step (a waterfall), not a slope.
const RIVER_STEP: f32 = 3.0;

/// How far past a river's half-width [`river_mesh`] looks for wet ground:
/// its carved channel strays from its line by up to this.
const RIVER_REACH: f32 = 3.0;

/// A sheet over the far sim's moving water ([`FarWater::surfaces`]): a
/// quad per coarse column at its surface, each corner the mean of the
/// columns round it whose surface is within [`FAR_JOIN`] of this column's,
/// so gently flowing water slopes instead of stepping, but a step in a river
/// (a fall between pools) stays a step: averaging across it tilted quads
/// through the banks, like broken glass. Flow in the UVs, as a river's.
///
/// [`FarWater::surfaces`]: crate::voxel_terrain::water::far::FarWater::surfaces
pub fn far_mesh(surfaces: &[(IVec2, f32, Vec2)]) -> Mesh {
    use crate::voxel_terrain::water::far::STEP;
    use std::collections::HashMap;
    let at: HashMap<IVec2, (f32, Vec2)> = surfaces.iter().map(|&(k, h, f)| (k, (h, f))).collect();
    let corner = |c: IVec2, own: f32| {
        let (mut h, mut f, mut n) = (0.0, Vec2::ZERO, 0.0);
        for k in [c - IVec2::ONE, c - IVec2::X, c - IVec2::Y, c] {
            if let Some(&(hk, fk)) = at.get(&k).filter(|&&(hk, _)| (hk - own).abs() <= FAR_JOIN) {
                (h, f, n) = (h + hk, f + fk, n + 1.0);
            }
        }
        (h / n, f / n)
    };
    let (mut positions, mut flows, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    // Corners shared by the quads that agree on them: keyed by the corner
    // and the height it took.
    let mut index: HashMap<(IVec2, u32), u32> = HashMap::new();
    for &(k, own, _) in surfaces {
        let quad = [k, k + IVec2::X, k + IVec2::ONE, k + IVec2::Y].map(|c| {
            let (h, f) = corner(c, own);
            *index.entry((c, h.to_bits())).or_insert_with(|| {
                let p = c * STEP;
                positions.push([p.x as f32, h, p.y as f32]);
                flows.push([f.x, f.y]);
                positions.len() as u32 - 1
            })
        });
        indices.extend_from_slice(&[quad[0], quad[2], quad[1], quad[0], quad[3], quad[2]]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, flows)
        .with_inserted_indices(Indices::U32(indices))
}

/// Far columns whose surfaces differ by more than this meet at a step in
/// [`far_mesh`], not a slope.
pub const FAR_JOIN: f32 = 1.5;

/// How fast a far river's ripples move on the level, in world units a
/// second.
const RIVER_FLOW: f32 = 1.2;

/// A sheet over water parked outside the window
/// ([`ParkedWater::surfaces`](crate::voxel_terrain::water::parked::ParkedWater::surfaces)):
/// a unit quad per column at its surface, in world samples.
pub fn surfaces_mesh(surfaces: &[(IVec2, f32)]) -> Mesh {
    let mut positions = Vec::with_capacity(surfaces.len() * 4);
    let mut indices = Vec::with_capacity(surfaces.len() * 6);
    for &(c, y) in surfaces {
        let base = positions.len() as u32;
        let (x, z) = (c.x as f32, c.y as f32);
        positions.extend_from_slice(&[[x, y, z], [x + 1.0, y, z], [x + 1.0, y, z + 1.0], [x, y, z + 1.0]]);
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_indices(Indices::U32(indices))
}

/// Spawns the sea around a window `window` wide in x and z, with a hole
/// over it if it `holds_sea` (its height spans the sea level).
#[allow(clippy::too_many_arguments)]
pub fn spawn_sea(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<SeaMaterial>,
    window: Vec2,
    origin: Vec3,
    holds_sea: bool,
    sun: Vec3,
    fog: (Color, f32, f32),
) {
    let holed = meshes.add(sea_mesh(window));
    let whole = meshes.add(sea_mesh(Vec2::ZERO));
    commands.insert_resource(SeaMeshes { holed: holed.clone(), whole: whole.clone() });
    let f = fog.0.to_linear();
    let uniform = SeaUniform {
        // w: daylight, as the water's.
        sun: sun.normalize().extend(1.0),
        fog_colour: Vec4::new(f.red, f.green, f.blue, 1.0),
        fog: Vec4::new(fog.1, fog.2, 0.0, 0.0),
        hole_min: Vec4::ZERO,
        hole_max: Vec4::ZERO,
    };
    let material = materials.add(SeaMaterial { uniform });
    let lakes = materials.add(SeaMaterial { uniform });
    commands.insert_resource(SeaMaterials { sea: material.clone(), lakes });
    commands.spawn((
        Name::new("Sea"),
        Sea,
        Mesh3d(if holds_sea { holed } else { whole }),
        MeshMaterial3d(material),
        Transform::from_translation(Vec3::new(origin.x, 0.0, origin.z)),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_leaves_the_window_open() {
        let window = Vec2::new(244.0, 244.0);
        let mesh = sea_mesh(window);
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        let Some(Indices::U32(idx)) = mesh.indices() else { panic!() };
        // Every triangle faces up, and none covers a point in the window.
        let inside = Vec2::new(120.0, 130.0);
        let mut covered_outside = false;
        for t in idx.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from_array(p[t[i] as usize]));
            assert!((b - a).cross(c - a).y > 0.0);
            let in_tri = |q: Vec2| {
                let s = |u: Vec3, v: Vec3| (v.x - u.x) * (q.y - u.z) - (v.z - u.z) * (q.x - u.x);
                let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
                (d1 >= 0.0) == (d2 >= 0.0) && (d2 >= 0.0) == (d3 >= 0.0)
            };
            assert!(!in_tri(inside));
            covered_outside |= in_tri(Vec2::new(-500.0, 120.0));
        }
        assert!(covered_outside);
    }

    /// Where a lake's water has gone, its sheet leaves the quads out.
    #[test]
    fn a_far_sheet_slopes_over_a_gentle_reach_and_steps_at_a_fall() {
        use crate::voxel_terrain::water::far::STEP;
        // A reach along x: gentle (0.5 a column), then a 6-unit fall.
        let heights = [10.0, 9.5, 9.0, 3.0, 2.5];
        let surfaces: Vec<_> = heights.iter().enumerate().map(|(i, &h)| (IVec2::new(i as i32, 0), h, Vec2::X)).collect();
        let mesh = far_mesh(&surfaces);
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        let Some(Indices::U32(idx)) = mesh.indices() else { panic!() };
        for (i, quad) in idx.as_chunks::<6>().0.iter().enumerate() {
            let own = heights[i];
            for &v in quad {
                let y = p[v as usize][1];
                // No corner leaves its column's surface by more than the
                // join: nothing tilts across the fall.
                assert!((y - own).abs() <= FAR_JOIN, "column {i} at {own}: corner at {y}");
            }
        }
        // Over the gentle reach, neighbours share their corner (a slope).
        let corner_y = |x: i32| p.iter().filter(|q| q[0] == (x * STEP) as f32 && q[2] == 0.0).map(|q| q[1]).collect::<Vec<_>>();
        assert_eq!(corner_y(1).len(), 1);
        assert!((corner_y(1)[0] - 9.75).abs() < 1e-5);
        // At the fall, two corners: one for each side.
        assert_eq!(corner_y(3).len(), 2);
    }

    #[test]
    fn a_lake_sheet_leaves_out_where_it_drained() {
        use crate::voxel_terrain::world::generator::WorldGen;
        let gen = WorldGen::default();
        let lake = (-4..4).flat_map(|z| (-4..4).map(move |x| IVec2::new(x, z))).find_map(|c| gen.lake_at(c)).unwrap();
        let count = |m: &Mesh| m.indices().map_or(0, |i| i.len());
        let full = count(&lake_mesh(&lake, gen.seed, |_| false));
        let half = lake_mesh(&lake, gen.seed, |p| p.x > lake.centre.x);
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(p)) = half.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        assert!(p.iter().all(|v| v[0] <= LAKE_GRID / 2.0 + 1e-3), "a quad on the dry side");
        // On the world's grid.
        assert!(p.iter().all(|v| ((lake.centre.x + v[0]) / LAKE_GRID).fract().abs().min(1.0 - ((lake.centre.x + v[0]) / LAKE_GRID).fract().abs()) < 1e-3));
        assert!(count(&half) > full / 4 && count(&half) < full * 3 / 4, "{} of {full}", count(&half));
        assert_eq!(count(&lake_mesh(&lake, gen.seed, |_| true)), 0);
    }

    /// A lake's sheet covers every point under its level inside its rim
    /// (where its water is) and nothing outside the rim.
    #[test]
    fn a_lake_sheet_covers_its_water_and_stays_inside_its_rim() {
        use crate::voxel_terrain::world::generator::WorldGen;
        let gen = WorldGen::default();
        let lakes: Vec<_> = (-4..4).flat_map(|z| (-4..4).map(move |x| IVec2::new(x, z))).filter_map(|c| gen.lake_at(c)).collect();
        assert!(!lakes.is_empty());
        for lake in &lakes {
            let mesh = lake_mesh(lake, gen.seed, |_| false);
            let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
            let Some(Indices::U32(idx)) = mesh.indices() else { panic!() };
            let tris: Vec<[Vec2; 3]> = idx.as_chunks::<3>().0.iter().map(|t| t.map(|i| Vec2::new(p[i as usize][0], p[i as usize][2]))).collect();
            let covered = |q: Vec2| {
                tris.iter().any(|[a, b, c]| {
                    let s = |u: Vec2, v: Vec2| (v - u).perp_dot(q - u);
                    // On an edge counts: both triangles of a quad round it.
                    let d = [s(*a, *b), s(*b, *c), s(*c, *a)];
                    d.iter().all(|&d| d >= -1e-3) || d.iter().all(|&d| d <= 1e-3)
                })
            };
            // Every triangle faces up.
            for [a, b, c] in &tris {
                assert!((b - a).perp_dot(c - a) < 0.0, "a triangle faces down");
            }
            let half = lake.radius * lake.stretch * 1.9;
            let mut q = -half;
            while q < half {
                let mut r = -half;
                while r < half {
                    let local = Vec2::new(q, r);
                    let w = lake.centre + local;
                    let d = lake.distance(w, gen.seed);
                    // A river's channel through the rim has its own sheet.
                    let river = gen.river_carve(w, Some(lake)).is_some_and(|c| c.through < lake.level + 1.0);
                    if d < LAKE_RIM && !river && gen.shape(w.x, w.y).height < lake.level {
                        assert!(covered(local), "water at {w} uncovered");
                    }
                    if covered(local) {
                        assert!(d < LAKE_RIM, "sheet outside the rim at {w}");
                    }
                    r += 1.7;
                }
                q += 1.7;
            }
        }
    }

    #[test]
    fn a_river_sheet_steps_down_a_fall_instead_of_leaving_it_dry() {
        use crate::voxel_terrain::world::rivers::RiverPoint;
        use bevy::render::mesh::VertexAttributeValues;
        // East, dropping 5 at x 10 (a waterfall in one cell).
        let points: Vec<_> = (0..6)
            .map(|k| {
                let x = k as f32 * 4.0;
                RiverPoint { p: Vec2::new(x, 0.0), level: if x <= 8.0 { 30.0 } else { 25.0 }, width: 3.0, depth: 1.5 }
            })
            .collect();
        let river = River { points, head: Vec2::ZERO, head_level: 30.0 };
        let mesh = river_mesh(&river, |p| Some(if p.x <= 10.0 { 30.0 } else { 25.0 }), |_| f32::MIN);
        let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        let Some(Indices::U32(idx)) = mesh.indices() else { panic!() };
        // Every cell along the line is covered, the fall's by a flat step.
        for x in 0..20 {
            let c = Vec2::new(x as f32 + 0.5, 0.5);
            let covered = idx.chunks(3).any(|t| {
                let [a, b, d] = [0, 1, 2].map(|i| Vec3::from_array(pos[t[i] as usize]));
                let centre = (a + b + d) / 3.0;
                (centre.xz() - c).abs().max_element() < 0.5 && (a.y.max(b.y).max(d.y) - a.y.min(b.y).min(d.y)) <= 1.0
            });
            assert!(covered, "cell {x} left dry");
        }
    }

    #[test]
    fn a_river_sheet_flows_downstream_never_overlaps_and_faces_up() {
        use crate::voxel_terrain::world::rivers::RiverPoint;
        use bevy::render::mesh::VertexAttributeValues;
        // East, flat; north, falling 1 a step; then back west beside the
        // first stretch, as a river winding through a pond does.
        let mut points = Vec::new();
        for k in 0..6 {
            points.push(RiverPoint { p: Vec2::new(k as f32 * 4.0, 0.0), level: 30.0, width: 3.0, depth: 1.5 });
        }
        for k in 1..4 {
            points.push(RiverPoint { p: Vec2::new(20.0, k as f32 * 4.0), level: 30.0 - k as f32, width: 3.0, depth: 1.5 });
        }
        for k in 1..6 {
            points.push(RiverPoint { p: Vec2::new(20.0 - k as f32 * 4.0, 6.0), level: 27.0, width: 3.0, depth: 1.5 });
        }
        let river = River { points, head: Vec2::ZERO, head_level: 30.0 };
        let mesh = river_mesh(&river, |_| None, |_| f32::MIN);
        let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        let Some(VertexAttributeValues::Float32x2(flow)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else { panic!("no flow") };
        let Some(Indices::U32(idx)) = mesh.indices() else { panic!() };
        let at = |x: f32, z: f32| {
            let i = pos.iter().position(|p| p[0] == x && p[2] == z).expect("a vertex there");
            (pos[i][1], Vec2::from_array(flow[i]))
        };
        // Downstream, faster where it falls.
        let (level, f) = at(8.0, 0.0);
        assert_eq!(level, 30.0);
        assert!(f.x > 0.0 && f.y.abs() < 1e-5 && (f.length() - RIVER_FLOW).abs() < 1e-5);
        let (_, f) = at(20.0, 2.0);
        assert!(f.y > 0.0 && f.length() > 2.0 * RIVER_FLOW, "{f}");
        let (_, f) = at(8.0, 6.0);
        assert!(f.x < 0.0);
        // Every triangle faces up, and no grid cell is covered twice.
        let mut seen = std::collections::HashSet::new();
        for t in idx.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from_array(pos[t[i] as usize]));
            assert!((b - a).cross(c - a).y > 0.0);
            let centre = (a + b + c) / 3.0;
            assert!(seen.insert(((centre.x * 3.0) as i32, (centre.z * 3.0) as i32)), "overlap at {centre}");
        }
        // The channel is covered across, not just along its line.
        assert!(pos.iter().any(|p| p[0] == 8.0 && p[2] == 2.0));
        assert!(pos.iter().any(|p| p[0] == 8.0 && p[2] == -2.0));
    }
}
