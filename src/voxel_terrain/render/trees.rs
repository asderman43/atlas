//! Tree meshes (`docs/foliage.md`): every tree a node holds, merged into one
//! flat-shaded, vertex-coloured mesh, in the node's local units (its
//! entity scales them back). Low-poly toon shapes after the art direction:
//! chunky trunks, blob and cone canopies, flat colour per face.
//!
//! Detail by the node's level (its distance): full shapes up to level 1
//! (about 360 units), simplified to level 3, then one shape per tree;
//! coarse nodes keep fewer trees ([`thinning`]), drawn wider so forests
//! keep their mass.

use bevy::{
    asset::RenderAssetUsages,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::{
        mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexAttributeValues},
        primitives::Aabb,
        render_resource::{AsBindGroup, PrimitiveTopology, RenderPipelineDescriptor, ShaderDefVal, ShaderRef, SpecializedMeshPipelineError, VertexFormat},
    },
};

use crate::voxel_terrain::world::{
    foliage::{thinning, Kind, Tree, Tuft},
    lod::NodeKey,
};

/// How much shape a tree gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Detail {
    Full,
    Mid,
    Far,
}

fn detail(level: u8) -> Detail {
    match level {
        0 | 1 => Detail::Full,
        2 | 3 => Detail::Mid,
        _ => Detail::Far,
    }
}

/// How much wider a coarse node draws its canopies: it keeps fewer trees
/// ([`thinning`]), and forests should keep their mass.
pub fn widening(level: u8) -> f32 {
    (thinning(level) as f32).powf(0.75).min(3.0)
}

/// sRGB to the linear values vertex colours take.
fn srgb(r: f32, g: f32, b: f32) -> Vec3 {
    Vec3::new(r, g, b).powf(2.2)
}

/// A tree vertex's colour, packed as sRGB (8 bits of linear would band
/// the dark greens); the shader makes it linear.
pub const ATTRIBUTE_TREE_COLOR: MeshVertexAttribute = MeshVertexAttribute::new("TreeColor", 988_540_101, VertexFormat::Unorm8x4);

/// Shared vertices and indices: faces are flat-shaded in the shader (from
/// the position's derivatives, as the terrain's are), so a vertex serves
/// every face round it.
#[derive(Default)]
pub(super) struct Builder {
    pub(super) positions: Vec<Vec3>,
    /// sRGB colour; alpha: the sway.
    pub(super) colors: Vec<[u8; 4]>,
    pub(super) indices: Vec<u32>,
}

impl Builder {
    fn vertex(&mut self, p: Vec3, color: Vec3) -> u32 {
        let c = (color.clamp(Vec3::ZERO, Vec3::ONE).powf(1.0 / 2.2) * 255.0).round();
        self.positions.push(p);
        self.colors.push([c.x as u8, c.y as u8, c.z as u8, 255]);
        self.positions.len() as u32 - 1
    }

    /// Sets vertex `v`'s sway, 0 to 1, in its colour's alpha: trees under
    /// a half, grass over (the shader fades grass with distance), to 254:
    /// 255 is [`GLOW`].
    fn sway(&mut self, v: u32, w: f32, grass: bool) {
        let a = (w.clamp(0.0, 1.0) * 126.0).round() as u8;
        self.colors[v as usize][3] = if grass { 128 + a } else { a };
    }

    /// Makes vertices `first..` glow: lit by their own colour, unswayed,
    /// faded with distance like grass.
    fn glow(&mut self, first: usize) {
        for c in &mut self.colors[first..] {
            c[3] = GLOW;
        }
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }

    /// A tapered prism from `base` to `top`, open at both ends.
    #[allow(clippy::too_many_arguments)]
    fn prism(&mut self, base: Vec3, top: Vec3, r0: f32, r1: f32, sides: u32, turn: f32, color: Vec3) {
        let first = self.positions.len() as u32;
        for i in 0..sides {
            let a = turn + i as f32 / sides as f32 * std::f32::consts::TAU;
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            self.vertex(base + d * r0, color * 0.85);
            self.vertex(top + d * r1, color);
        }
        for i in 0..sides {
            let (a0, b0) = (first + 2 * i, first + 2 * i + 1);
            let j = (i + 1) % sides;
            let (a1, b1) = (first + 2 * j, first + 2 * j + 1);
            self.tri(a0, b1, a1);
            self.tri(a0, b0, b1);
        }
    }

    /// A cone of `height` over a ring of `radius` at `base`, with its
    /// underside when `closed`.
    #[allow(clippy::too_many_arguments)]
    fn cone(&mut self, base: Vec3, height: f32, radius: f32, sides: u32, turn: f32, closed: bool, color: Vec3) {
        let tip = self.vertex(base + Vec3::Y * height, color * 1.08);
        let first = self.positions.len() as u32;
        for i in 0..sides {
            let a = turn + i as f32 / sides as f32 * std::f32::consts::TAU;
            self.vertex(base + Vec3::new(a.cos(), 0.0, a.sin()) * radius, color * 0.9);
        }
        let centre = closed.then(|| self.vertex(base + Vec3::Y * 0.05 * height, color * 0.6));
        for i in 0..sides {
            let (a, b) = (first + i, first + (i + 1) % sides);
            self.tri(a, tip, b);
            if let Some(c) = centre {
                self.tri(a, b, c);
            }
        }
    }

    /// A blob: an icosahedron (full) or octahedron, scaled by `r` and
    /// turned by `turn`; darker underneath.
    fn blob(&mut self, c: Vec3, r: Vec3, turn: f32, fine: bool, color: Vec3) {
        let rot = Quat::from_rotation_y(turn);
        let first = self.positions.len() as u32;
        let put = |b: &mut Self, v: Vec3| {
            let shade = 0.78 + 0.27 * (v.y * 0.5 + 0.5);
            b.vertex(c + rot * (v * r), color * shade);
        };
        if fine {
            let t = (1.0 + 5f32.sqrt()) / 2.0;
            for v in [
                Vec3::new(-1.0, t, 0.0),
                Vec3::new(1.0, t, 0.0),
                Vec3::new(-1.0, -t, 0.0),
                Vec3::new(1.0, -t, 0.0),
                Vec3::new(0.0, -1.0, t),
                Vec3::new(0.0, 1.0, t),
                Vec3::new(0.0, -1.0, -t),
                Vec3::new(0.0, 1.0, -t),
                Vec3::new(t, 0.0, -1.0),
                Vec3::new(t, 0.0, 1.0),
                Vec3::new(-t, 0.0, -1.0),
                Vec3::new(-t, 0.0, 1.0),
            ] {
                put(self, v.normalize());
            }
            const F: [[u32; 3]; 20] = [
                [0, 11, 5],
                [0, 5, 1],
                [0, 1, 7],
                [0, 7, 10],
                [0, 10, 11],
                [1, 5, 9],
                [5, 11, 4],
                [11, 10, 2],
                [10, 7, 6],
                [7, 1, 8],
                [3, 9, 4],
                [3, 4, 2],
                [3, 2, 6],
                [3, 6, 8],
                [3, 8, 9],
                [4, 9, 5],
                [2, 4, 11],
                [6, 2, 10],
                [8, 6, 7],
                [9, 8, 1],
            ];
            for f in F {
                self.tri(first + f[0], first + f[1], first + f[2]);
            }
        } else {
            // +x, +y, +z, -x, -y, -z.
            for v in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Y, Vec3::NEG_Z] {
                put(self, v);
            }
            let (x, y, z, nx, ny, nz) = (first, first + 1, first + 2, first + 3, first + 4, first + 5);
            for (a, b) in [(x, z), (z, nx), (nx, nz), (nz, x)] {
                self.tri(a, y, b);
                self.tri(b, ny, a);
            }
        }
    }
}

/// Linear luminance weights.
const LUM: Vec3 = Vec3::new(0.3, 0.59, 0.11);

/// `c` at luminance 1.
fn unit_lum(c: Vec3) -> Vec3 {
    c / c.dot(LUM)
}

/// A canopy colour `c` (linear) tinted (-1..1: yellower to bluer), dried
/// toward straw and turned to autumn's orange, red or gold (picked by the
/// tint), keeping its brightness so the faces' shading stays. `cards.wgsl`
/// `leaves` is the same, for the impostors.
pub fn leaves(c: Vec3, tint: f32, dry: f32, autumn: f32) -> Vec3 {
    let c = c * Vec3::new(1.0 + 0.18 * tint, 1.0 + 0.06 * tint, 1.0 - 0.15 * tint);
    let l = c.dot(LUM);
    let c = c.lerp(unit_lum(srgb(0.55, 0.52, 0.18)) * l * 1.6, 0.45 * dry);
    let hue = if tint < -0.33 {
        srgb(0.72, 0.16, 0.08)
    } else if tint < 0.33 {
        srgb(0.85, 0.42, 0.08)
    } else {
        srgb(0.88, 0.68, 0.12)
    };
    c.lerp(unit_lum(hue) * l * 1.3, autumn)
}

/// The tree's colours: canopy, trunk.
fn colours(tree: &Tree) -> (Vec3, Vec3) {
    let (canopy, trunk) = match tree.kind {
        Kind::Broadleaf => (srgb(0.27, 0.52, 0.13), srgb(0.40, 0.27, 0.15)),
        Kind::Conifer => (srgb(0.12, 0.34, 0.20), srgb(0.36, 0.24, 0.14)),
        Kind::Birch => (srgb(0.52, 0.66, 0.22), srgb(0.86, 0.84, 0.78)),
        Kind::Snag => (srgb(0.42, 0.38, 0.33), srgb(0.45, 0.40, 0.35)),
        Kind::Bush => (srgb(0.30, 0.55, 0.15), srgb(0.40, 0.27, 0.15)),
        Kind::Cactus => (srgb(0.24, 0.48, 0.20), srgb(0.24, 0.48, 0.20)),
        Kind::Acacia => (srgb(0.40, 0.50, 0.14), srgb(0.42, 0.30, 0.20)),
    };
    // Conifers and cacti keep their green.
    let autumn = if matches!(tree.kind, Kind::Broadleaf | Kind::Birch | Kind::Bush | Kind::Acacia) { tree.autumn } else { 0.0 };
    (leaves(canopy, tree.tint, tree.dry, autumn), trunk)
}

/// Adds one tree, in world units relative to `origin`.
pub(super) fn add_tree(b: &mut Builder, tree: &Tree, origin: Vec3, detail: Detail, wide: f32) {
    let h = tree.height();
    let root = tree.root - origin;
    let (canopy, bark) = colours(tree);
    let turn = tree.yaw;
    // Up the trunk, leaning.
    let up = |y: f32| root + Vec3::new(tree.lean.x * y, y, tree.lean.y * y);
    let side = |a: f32, d: f32| Vec3::new((turn + a).cos(), 0.0, (turn + a).sin()) * d;
    let r = tree.trunk();
    match (tree.kind, detail) {
        (Kind::Broadleaf, Detail::Full) => {
            b.prism(up(-1.0), up(0.6 * h), r, r * 0.7, 6, turn, bark);
            b.blob(up(0.68 * h), Vec3::new(0.34, 0.27, 0.34) * h, turn, true, canopy);
            b.blob(up(0.55 * h) + side(0.0, 0.24 * h), Vec3::splat(0.21 * h), turn + 1.0, true, canopy * 0.95);
            b.blob(up(0.6 * h) + side(2.4, 0.22 * h), Vec3::splat(0.19 * h), turn + 2.0, true, canopy * 1.05);
        }
        (Kind::Conifer, Detail::Full) => {
            b.prism(up(-1.0), up(0.35 * h), r, r * 0.8, 6, turn, bark);
            for (i, (y, height, radius)) in [(0.15, 0.42, 0.29), (0.38, 0.36, 0.23), (0.6, 0.4, 0.16)].into_iter().enumerate() {
                b.cone(up(y * h), height * h, radius * h, 7, turn + i as f32, true, canopy * (0.92 + 0.06 * i as f32));
            }
        }
        (Kind::Birch, Detail::Full) => {
            b.prism(up(-1.0), up(0.75 * h), r, r * 0.6, 5, turn, bark);
            b.blob(up(0.72 * h), Vec3::new(0.2, 0.3, 0.2) * h, turn, true, canopy);
            b.blob(up(0.5 * h) + side(1.0, 0.13 * h), Vec3::new(0.15, 0.2, 0.15) * h, turn + 1.0, true, canopy * 0.95);
        }
        (Kind::Snag, Detail::Full) => {
            b.prism(up(-1.0), up(h), r, r * 0.3, 5, turn, bark);
            for (a, y) in [(0.0, 0.55), (2.5, 0.7)] {
                let from = up(y * h);
                b.prism(from, from + side(a, 0.25 * h) + Vec3::Y * 0.12 * h, r * 0.4, r * 0.15, 4, turn, bark);
            }
        }
        (Kind::Bush, Detail::Full) => {
            b.blob(root + Vec3::Y * 0.5 * h, Vec3::new(0.75, 0.55, 0.75) * h, turn, true, canopy);
            b.blob(root + Vec3::Y * 0.35 * h + side(0.0, 0.5 * h), Vec3::splat(0.4 * h), turn + 1.0, true, canopy * 0.92);
        }
        (Kind::Cactus, Detail::Full | Detail::Mid) => {
            // A column and two arms that bend up.
            let sides = if detail == Detail::Full { 7 } else { 4 };
            b.prism(up(-0.5), up(h), r, r * 0.85, sides, turn, canopy);
            for (a, y, l) in [(0.0, 0.4, 0.55), (std::f32::consts::PI, 0.55, 0.4)] {
                let elbow = up(y * h) + side(a, 0.32 * h * l);
                b.prism(up(y * h), elbow, r * 0.6, r * 0.6, sides.min(5), turn, canopy);
                b.prism(elbow - Vec3::Y * r * 0.5, elbow + Vec3::Y * 0.3 * h * l, r * 0.6, r * 0.5, sides.min(5), turn, canopy * 0.95);
            }
        }
        (Kind::Cactus, Detail::Far) => b.prism(up(-0.5), up(h), r * wide, r * 0.85 * wide, 3, turn, canopy),
        (Kind::Acacia, Detail::Full) => {
            // A forked trunk, a wide flat crown on each fork.
            b.prism(up(-1.0), up(0.45 * h), r, r * 0.8, 6, turn, bark);
            for (a, d) in [(0.0, 0.18), (2.6, 0.16)] {
                let fork = up(0.72 * h) + side(a, d * h);
                b.prism(up(0.42 * h), fork, r * 0.6, r * 0.45, 5, turn, bark);
                b.blob(fork + Vec3::Y * 0.08 * h, Vec3::new(0.34, 0.08, 0.34) * h, turn + a, true, canopy);
            }
            b.blob(up(0.86 * h), Vec3::new(0.42, 0.09, 0.42) * h, turn, true, canopy * 1.04);
        }
        (Kind::Acacia, Detail::Mid | Detail::Far) => {
            b.prism(up(-1.0), up(0.8 * h), r, r * 0.6, 3, turn, bark);
            b.blob(up(0.84 * h), Vec3::new(0.5, 0.1, 0.5) * h * Vec3::new(wide, 1.0, wide), turn, false, canopy);
        }
        (Kind::Conifer, Detail::Mid) => {
            b.prism(up(-1.0), up(0.3 * h), r, r, 3, turn, bark);
            b.cone(up(0.15 * h), 0.5 * h, 0.29 * h * wide, 5, turn, false, canopy);
            b.cone(up(0.5 * h), 0.5 * h, 0.2 * h * wide, 5, turn + 1.0, false, canopy);
        }
        (Kind::Snag, Detail::Mid) => b.prism(up(-1.0), up(h), r, r * 0.3, 3, turn, bark),
        (Kind::Bush, Detail::Mid) => b.blob(root + Vec3::Y * 0.5 * h, Vec3::new(0.8, 0.55, 0.8) * h * wide, turn, false, canopy),
        (_, Detail::Mid) => {
            let top = if tree.kind == Kind::Birch { 0.72 } else { 0.62 };
            b.prism(up(-1.0), up(top * h), r, r, 3, turn, bark);
            let rad = if tree.kind == Kind::Birch { Vec3::new(0.22, 0.3, 0.22) } else { Vec3::new(0.4, 0.3, 0.4) };
            b.blob(up(top * h), rad * h * Vec3::new(wide, 1.0, wide), turn, false, canopy);
        }
        (Kind::Conifer, Detail::Far) => b.cone(up(0.0), h, 0.29 * h * wide, 4, turn, false, canopy),
        (Kind::Snag, Detail::Far) => {}
        (Kind::Bush, Detail::Far) => b.blob(root + Vec3::Y * 0.5 * h, Vec3::new(0.8, 0.55, 0.8) * h * wide, turn, false, canopy),
        (_, Detail::Far) => {
            let rad = if tree.kind == Kind::Birch { Vec3::new(0.22, 0.4, 0.22) } else { Vec3::new(0.4, 0.4, 0.4) };
            b.blob(up(0.55 * h), rad * h * Vec3::new(wide, 1.0, wide), turn, false, canopy);
        }
    }
}

/// A vertex alpha marking glowing vertices (cave mushrooms).
pub const GLOW: u8 = 255;

/// Adds a cluster of glowing mushrooms (`foliage::mushrooms`): one to
/// three, each a dim stem under a glowing cap of hue `hue`.
fn add_shrooms(b: &mut Builder, tuft: &Tuft, hue: u8, origin: Vec3) {
    const CAPS: [Vec3; 3] = [Vec3::new(0.25, 0.95, 0.85), Vec3::new(0.7, 0.4, 1.0), Vec3::new(1.0, 0.65, 0.2)];
    let cap = CAPS[hue as usize % CAPS.len()];
    let count = 1 + ((tuft.tint + 1.0) * 1.49) as usize;
    for k in 0..count {
        let a = tuft.yaw + k as f32 * 2.3;
        let s = [1.0, 0.7, 0.5][k];
        let h = tuft.height * s;
        let foot = tuft.root - origin + Vec3::new(a.cos(), 0.0, a.sin()) * 0.22 * k as f32 - Vec3::Y * 0.05;
        let top = foot + Vec3::new(a.cos() * 0.04, h, a.sin() * 0.04);
        let stem = b.positions.len();
        b.prism(foot, top, 0.045 * s + 0.02, 0.035 * s + 0.015, 5, a, cap.lerp(Vec3::splat(0.6), 0.75) * 0.25);
        let lit = b.positions.len();
        for v in stem..lit {
            b.sway(v as u32, 0.0, false);
        }
        b.cone(top - Vec3::Y * 0.06 * s, 0.13 * s + 0.02, 0.16 * s + 0.04, 6, a, true, cap);
        b.glow(lit);
    }
}

/// Adds a tuft of grass (three blades), or a flower (two blades and a
/// head), relative to `origin`. Blade tips sway fully, roots not at all.
fn add_tuft(b: &mut Builder, tuft: &Tuft, origin: Vec3) {
    if let Some(hue) = tuft.glow {
        return add_shrooms(b, tuft, hue, origin);
    }
    const FLOWERS: [Vec3; 4] = [Vec3::new(0.95, 0.95, 0.9), Vec3::new(0.98, 0.85, 0.25), Vec3::new(0.9, 0.35, 0.3), Vec3::new(0.55, 0.6, 0.95)];
    let root = tuft.root - origin;
    let h = tuft.height;
    let t = tuft.tint;
    let base = (srgb(0.22, 0.42, 0.09) * (1.0 + 0.1 * t)).lerp(srgb(0.42, 0.40, 0.14), 0.6 * tuft.dry);
    let tip = (srgb(0.5, 0.76, 0.26) * Vec3::new(1.0 + 0.12 * t, 1.0 + 0.05 * t, 1.0 - 0.1 * t)).lerp(srgb(0.78, 0.70, 0.34), 0.7 * tuft.dry);
    let blades = if tuft.flower.is_some() { 2 } else { 3 };
    for k in 0..blades {
        let a = tuft.yaw + k as f32 * std::f32::consts::TAU / 3.0;
        let (d, side) = (Vec3::new(a.cos(), 0.0, a.sin()), Vec3::new(-a.sin(), 0.0, a.cos()));
        let foot = root + d * 0.06 - Vec3::Y * 0.05;
        let l = b.vertex(foot - side * 0.07, base);
        let r = b.vertex(foot + side * 0.07, base);
        let top = b.vertex(root + d * 0.3 * h + Vec3::Y * h * (1.0 - 0.1 * k as f32), tip);
        b.tri(l, top, r);
        b.sway(l, 0.0, true);
        b.sway(r, 0.0, true);
        b.sway(top, 1.0, true);
    }
    if let Some(f) = tuft.flower {
        let first = b.positions.len();
        b.blob(root + Vec3::Y * (h + 0.1), Vec3::new(0.12, 0.08, 0.12), tuft.yaw, false, srgb(FLOWERS[f as usize].x, FLOWERS[f as usize].y, FLOWERS[f as usize].z));
        for v in first..b.positions.len() {
            b.sway(v as u32, 1.0, true);
        }
    }
}

/// Node `key`'s trees and grass as one mesh in its local units, its box,
/// and its triangle count; `None` without either.
pub fn foliage_mesh(key: NodeKey, trees: &[Tree], tufts: &[Tuft]) -> Option<(Mesh, Aabb, usize)> {
    if trees.is_empty() && tufts.is_empty() {
        return None;
    }
    let detail = detail(key.level);
    let wide = widening(key.level);
    let origin = key.sample_origin().as_vec3();
    let mut b = Builder::default();
    for tree in trees {
        let first = b.positions.len();
        add_tree(&mut b, tree, origin, detail, wide);
        // Swaying more the higher up the tree.
        let (root, h) = (tree.root.y - origin.y, tree.height());
        for v in first..b.positions.len() {
            let w = ((b.positions[v].y - root) / h).clamp(0.0, 1.0);
            b.sway(v as u32, w * w, false);
        }
    }
    for tuft in tufts {
        add_tuft(&mut b, tuft, origin);
    }
    if b.indices.is_empty() {
        return None;
    }
    let scale = 1.0 / key.step() as f32;
    let positions: Vec<[f32; 3]> = b.positions.iter().map(|p| (*p * scale).to_array()).collect();
    let (lo, hi) = b.positions.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p * scale), hi.max(*p * scale)));
    let triangles = b.indices.len() / 3;
    let n = positions.len();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(ATTRIBUTE_TREE_COLOR, VertexAttributeValues::Unorm8x4(b.colors));
    mesh.insert_indices(if n <= 1 << 16 { Indices::U16(b.indices.iter().map(|&i| i as u16).collect()) } else { Indices::U32(b.indices) });
    Some((mesh, Aabb::from_min_max(lo, hi), triangles))
}

/// The trunks as world-space triangles, for the character to bump into: a
/// hexagonal prism each, from below the ground to the canopy.
pub fn trunk_triangles(trees: &[Tree]) -> Vec<[Vec3; 3]> {
    let mut b = Builder::default();
    for tree in trees {
        let r = tree.trunk();
        if r <= 0.0 {
            continue;
        }
        let h = tree.height() * if tree.kind == Kind::Conifer { 0.3 } else { 0.55 };
        let top = tree.root + Vec3::new(tree.lean.x * h, h, tree.lean.y * h);
        b.prism(tree.root - Vec3::Y, top, r, r * 0.8, 6, tree.yaw, Vec3::ONE);
    }
    b.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| b.positions[i as usize])).collect()
}

/// The tree material: Bevy's PBR over the vertex colours, matte, with
/// canopies dithered away where they would hide the view (`trees.wgsl`).
pub type TreeMaterial = ExtendedMaterial<StandardMaterial, TreeExtension>;

/// The extension half of [`TreeMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TreeExtension {
    /// xyz: the point the camera looks at (the character); w: 1 to fade
    /// trees in the line of sight to it. Kept by [`follow_focus`].
    #[uniform(100)]
    pub focus: Vec4,
    /// x: the wind's strength (0 holds still: screenshot runs, so two runs
    /// compare pixel for pixel); y: seconds a level change's crossfade
    /// takes ([`tree_fade`]); z: snow lying, w: the snow line it lies above
    /// (`weather::run_weather`).
    #[uniform(101)]
    pub wind: Vec4,
}

impl MaterialExtension for TreeExtension {
    fn vertex_shader() -> ShaderRef {
        "shaders/trees.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/trees.wgsl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/trees.wgsl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "shaders/trees.wgsl".into()
    }

    /// Every pass reads the packed vertex with the shader's own vertex
    /// stage.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Blades are single triangles: both sides drawn.
        descriptor.primitive.cull_mode = None;
        // Every pass reads the packed colour: its alpha is the sway, and the
        // prepasses (depth, shadows) must sway alike.
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0), ATTRIBUTE_TREE_COLOR.at_shader_location(1)])?];
        let prepass = descriptor.vertex.shader_defs.iter().any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == "PREPASS_PIPELINE"));
        // The vertex output's uv marks grass (every pass), its colour the
        // colour (the main pass).
        let mut defs = vec![&mut descriptor.vertex.shader_defs];
        if let Some(f) = descriptor.fragment.as_mut() {
            defs.push(&mut f.shader_defs);
        }
        for d in defs {
            d.push("VERTEX_UVS_A".into());
            if !prepass {
                d.push("VERTEX_COLORS".into());
            }
        }
        Ok(())
    }
}

/// Seconds a level change's tree crossfade takes (`docs/far-trees.md`):
/// 0.4, or `BEVY_VERSE_TREE_FADE` (to watch one).
pub fn tree_fade() -> f32 {
    std::env::var("BEVY_VERSE_TREE_FADE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.4f32).max(0.01)
}

pub fn tree_material() -> TreeMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.9,
            reflectance: 0.15,
            // Its discard must run in the prepasses too: a masked material
            // gets their fragment shader.
            alpha_mode: AlphaMode::Mask(0.5),
            ..default()
        },
        extension: TreeExtension {
            focus: Vec4::ZERO,
            wind: Vec4::new(if std::env::var_os("BEVY_VERSE_SCREENSHOT").is_some() { 0.0 } else { 1.0 }, tree_fade(), 0.0, 0.0),
        },
    }
}

/// Keeps the tree material's focus on what the orbit camera looks at.
pub fn follow_focus(lod: Option<Res<crate::voxel_terrain::stream::TerrainLod>>, orbit: Query<&bevy_panorbit_camera::PanOrbitCamera>, mut materials: ResMut<Assets<TreeMaterial>>) {
    let (Some(lod), Ok(orbit)) = (lod, orbit.single()) else { return };
    let focus = orbit.focus.extend(1.0);
    let Some(m) = materials.get(&lod.tree_material) else { return };
    if m.extension.focus.distance_squared(focus) > 1e-4 {
        if let Some(m) = materials.get_mut(&lod.tree_material) {
            m.extension.focus = focus;
        }
    }
}
