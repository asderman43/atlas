//! Grass and mushroom meshes (`docs/design/foliage.md`): every tuft a node holds, merged into
//! one flat-shaded, vertex-coloured mesh, in the node's local units (its entity scales them
//! back). Trees are drawn from models (`models`).

use bevy::{
    asset::RenderAssetUsages,
    camera::primitives::Aabb,
    mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat},
    shader::{ShaderDefVal, ShaderRef},
};

use atlas_world::{
    foliage::{thinning, Tuft},
    lod::NodeKey,
};

use crate::render::draw::DrawMode;

/// How much wider a coarse node draws its canopies: it keeps fewer trees
/// ([`thinning`]), and forests should keep their mass.
pub fn widening(level: u8) -> f32 {
    (thinning(level) as f32).powf(0.75).min(3.0)
}

/// sRGB to the linear values vertex colours take.
fn srgb(r: f32, g: f32, b: f32) -> Vec3 {
    Vec3::new(r, g, b).powf(2.2)
}

/// A grass vertex's colour, packed as sRGB (8 bits of linear would band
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

    /// Sets vertex `v`'s sway, 0 to 1, in its colour's alpha: what stands
    /// still under a half, grass over (the shader fades grass with
    /// distance), to 254: 255 is [`GLOW`].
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

    /// A blob: an octahedron scaled by `r` and turned by `turn`; darker
    /// underneath.
    fn blob(&mut self, c: Vec3, r: Vec3, turn: f32, color: Vec3) {
        let rot = Quat::from_rotation_y(turn);
        let first = self.positions.len() as u32;
        // +x, +y, +z, -x, -y, -z.
        for v in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Y, Vec3::NEG_Z] {
            let shade = 0.78 + 0.27 * (v.y * 0.5 + 0.5);
            self.vertex(c + rot * (v * r), color * shade);
        }
        let (x, y, z, nx, ny, nz) = (first, first + 1, first + 2, first + 3, first + 4, first + 5);
        for (a, b) in [(x, z), (z, nx), (nx, nz), (nz, x)] {
            self.tri(a, y, b);
            self.tri(b, ny, a);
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
        b.blob(root + Vec3::Y * (h + 0.1), Vec3::new(0.12, 0.08, 0.12), tuft.yaw, srgb(FLOWERS[f as usize].x, FLOWERS[f as usize].y, FLOWERS[f as usize].z));
        for v in first..b.positions.len() {
            b.sway(v as u32, 1.0, true);
        }
    }
}

/// Node `key`'s grass and mushrooms as one mesh in its local units, its box,
/// and its triangle count; `None` without any.
pub fn foliage_mesh(key: NodeKey, tufts: &[Tuft]) -> Option<(Mesh, Aabb, usize)> {
    if tufts.is_empty() {
        return None;
    }
    let origin = key.sample_origin().as_vec3();
    let mut b = Builder::default();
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

/// The grass material: Bevy's PBR over the vertex colours, matte, faded
/// with distance (`trees.wesl`).
pub type TreeMaterial = ExtendedMaterial<StandardMaterial, TreeExtension>;

/// The extension half of [`TreeMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(DrawMode)]
pub struct TreeExtension {
    /// x: the wind's strength (0 holds still: screenshot runs, so two runs
    /// compare pixel for pixel); y: seconds a level change's crossfade
    /// takes ([`tree_fade`]); zw unused.
    #[uniform(101)]
    pub wind: Vec4,
    /// The debug draw mode (`render/draw.rs`): the pipeline key.
    pub draw: DrawMode,
}

impl From<&TreeExtension> for DrawMode {
    fn from(m: &TreeExtension) -> Self {
        m.draw
    }
}

impl MaterialExtension for TreeExtension {
    fn vertex_shader() -> ShaderRef {
        "shaders/foliage/trees.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/foliage/trees.wesl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/foliage/trees.wesl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "shaders/foliage/trees.wesl".into()
    }

    /// Every pass reads the packed vertex with the shader's own vertex
    /// stage.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Blades are single triangles: both sides drawn.
        descriptor.primitive.cull_mode = None;
        crate::render::draw::specialize(key.bind_group_data, descriptor);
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

/// Seconds a level change's tree crossfade takes (`docs/design/far-trees.md`):
/// 0.4, or `ATLAS_TREE_FADE` (to watch one).
pub fn tree_fade() -> f32 {
    crate::dev::config::config().tree_fade
}

pub fn tree_material() -> TreeMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.9,
            reflectance: 0.15,
            unlit: !crate::render::light::lit(),
            // Its discard must run in the prepasses too: a masked material
            // gets their fragment shader.
            alpha_mode: AlphaMode::Mask(0.5),
            ..default()
        },
        extension: TreeExtension {
            wind: Vec4::new(if crate::dev::config::config().scripted() { 0.0 } else { 1.0 }, tree_fade(), 0.0, 0.0),
            draw: DrawMode::Normal,
        },
    }
}

