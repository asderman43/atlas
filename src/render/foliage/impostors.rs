//! Far trees as cards (`docs/design/far-trees.md`, step 2): from [`CARD_LEVEL`] a tree is one
//! card turned toward the camera about its upright axis (`cards.wesl`), showing the two views
//! nearest the camera's azimuth, blended, from the atlas `bake.rs` makes of the models at
//! start-up.

use bevy::{
    asset::RenderAssetUsages,
    camera::primitives::Aabb,
    mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat},
    shader::ShaderRef,
};

use crate::render::{
    draw::DrawMode,
    foliage::models::library::{variant, HABITS, SEEDS},
};
use atlas_world::foliage::{Kind, Tree};

pub use super::bake::{atlas_images, bake, Atlas};

/// Nodes at this level and coarser (about 240 units and more) draw their trees as cards; the
/// finer ones as models.
pub const CARD_LEVEL: u8 = 2;

/// The kinds, in the order of the models and the atlas.
pub const KINDS: [Kind; 7] = [Kind::Broadleaf, Kind::Conifer, Kind::Birch, Kind::Snag, Kind::Bush, Kind::Cactus, Kind::Acacia];

/// A kind's place in [`KINDS`].
pub fn kind_index(kind: Kind) -> usize {
    KINDS.iter().position(|&k| k == kind).unwrap_or(0)
}

/// Per card vertex: half width, height (world units), the tree's yaw, and
/// its leaves ([`pack_leaves`]: tint, dryness, autumn).
pub const ATTRIBUTE_CARD: MeshVertexAttribute = MeshVertexAttribute::new("Card", 988_540_201, VertexFormat::Float32x4);
/// Per card vertex: its corner (bits 0–1: x, y) and shape, kind × habit (from bit 2).
pub const ATTRIBUTE_CARD_CORNER: MeshVertexAttribute = MeshVertexAttribute::new("CardCorner", 988_540_202, VertexFormat::Uint32);

/// A tree's tint (-1..1), dryness and autumn (0..1) in one float, a
/// hundredth apart: `cards.wesl` unpacks it.
pub fn pack_leaves(tint: f32, dry: f32, autumn: f32) -> f32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 100.0).round();
    q((tint + 1.0) * 0.5) + 101.0 * q(dry) + 10201.0 * q(autumn)
}

/// The cards for a node's trees, in its local units (positions are the
/// roots: `cards.wesl` spreads the corners), its box, and its triangle
/// count. `wide` widens canopies as `foliage_mesh` does for thinned nodes.
pub fn cards_mesh(trees: &[Tree], origin: Vec3, step: i32, wide: f32, extents: &[Vec2; KINDS.len()]) -> Option<(Mesh, Aabb, usize)> {
    if trees.is_empty() {
        return None;
    }
    let scale = 1.0 / step as f32;
    let (mut positions, mut cards, mut corners, mut indices) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for tree in trees {
        let k = kind_index(tree.kind);
        let e = extents[k] * tree.scale;
        let (w, h) = (e.x * wide, e.y);
        // The habit of the model this tree is near by.
        let shape = (k * HABITS + variant(tree.cell) / SEEDS) as u32;
        let root = (tree.root - origin) * scale;
        let first = positions.len() as u32;
        for c in 0..4u32 {
            positions.push(root.to_array());
            cards.push([w, h, tree.yaw, pack_leaves(tree.tint, tree.dry, tree.autumn)]);
            corners.push(c | shape << 2);
        }
        indices.extend([first, first + 1, first + 3, first, first + 3, first + 2]);
        // Turned any way, the card stays within its width round the root.
        let reach = Vec3::new(w, 0.0, w) * scale;
        lo = lo.min(root - reach);
        hi = hi.max(root + reach + Vec3::Y * h * scale);
    }
    let triangles = indices.len() / 3;
    let n = positions.len();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(ATTRIBUTE_CARD, VertexAttributeValues::Float32x4(cards));
    mesh.insert_attribute(ATTRIBUTE_CARD_CORNER, VertexAttributeValues::Uint32(corners));
    mesh.insert_indices(if n <= 1 << 16 { Indices::U16(indices.iter().map(|&i| i as u16).collect()) } else { Indices::U32(indices) });
    Some((mesh, Aabb::from_min_max(lo, hi), triangles))
}

/// The card material: Bevy's PBR lit from the atlas (`cards.wesl`).
pub type CardMaterial = ExtendedMaterial<StandardMaterial, CardExtension>;

/// The extension half of [`CardMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(DrawMode)]
pub struct CardExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub albedo: Handle<Image>,
    #[texture(102, dimension = "2d_array")]
    #[sampler(103)]
    pub normal: Handle<Image>,
    /// x: seconds a crossfade takes (as the trees' `wind.y`).
    #[uniform(104)]
    pub params: Vec4,
    /// The debug draw mode (`render/draw.rs`): the pipeline key.
    pub draw: DrawMode,
}

impl From<&CardExtension> for DrawMode {
    fn from(m: &CardExtension) -> Self {
        m.draw
    }
}

impl MaterialExtension for CardExtension {
    fn vertex_shader() -> ShaderRef {
        "shaders/foliage/cards.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/foliage/cards.wesl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/foliage/cards.wesl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "shaders/foliage/cards.wesl".into()
    }

    /// Every pass reads the card vertex with the shader's own vertex stage;
    /// its outputs carry the atlas coordinates (uv), the crossfade and view
    /// blend (uv_b) and the two layers and tint (colour).
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        crate::render::draw::specialize(key.bind_group_data, descriptor);
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            ATTRIBUTE_CARD.at_shader_location(1),
            ATTRIBUTE_CARD_CORNER.at_shader_location(2),
        ])?];
        let mut defs = vec![&mut descriptor.vertex.shader_defs];
        if let Some(f) = descriptor.fragment.as_mut() {
            defs.push(&mut f.shader_defs);
        }
        for d in defs {
            d.push("VERTEX_UVS_A".into());
            d.push("VERTEX_UVS_B".into());
            d.push("VERTEX_COLORS".into());
        }
        Ok(())
    }
}

/// The card material over a baked atlas.
pub fn card_material(albedo: Handle<Image>, normal: Handle<Image>, fade: f32) -> CardMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.9,
            reflectance: 0.15,
            unlit: !crate::render::light::lit(),
            // Its discard must run in the prepasses too.
            alpha_mode: AlphaMode::Mask(0.5),
            ..default()
        },
        extension: CardExtension { albedo, normal, params: Vec4::new(fade, 0.0, 0.0, 0.0), draw: DrawMode::Normal },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_two_triangles_inside_its_box() {
        let atlas_ext = [Vec2::new(4.0, 9.0); KINDS.len()];
        let trees: Vec<Tree> = (0..3)
            .map(|i| Tree { cell: IVec2::ZERO, root: Vec3::new(100.0 + 7.0 * i as f32, 20.0, 50.0), kind: KINDS[i], scale: 1.0 + 0.1 * i as f32, yaw: i as f32, lean: Vec2::ZERO, tint: 0.0, dry: 0.0, autumn: 0.0 })
            .collect();
        let (mesh, aabb, triangles) = cards_mesh(&trees, Vec3::new(64.0, 0.0, 0.0), 16, 2.0, &atlas_ext).unwrap();
        assert_eq!(triangles, 6);
        assert_eq!(mesh.count_vertices(), 12);
        // Every corner, turned any way, lies in the box (local units).
        for t in &trees {
            let root = (t.root - Vec3::new(64.0, 0.0, 0.0)) / 16.0;
            let (w, h) = (4.0 * t.scale * 2.0 / 16.0, 9.0 * t.scale / 16.0);
            for a in 0..16 {
                let right = Vec3::new((a as f32).cos(), 0.0, (a as f32).sin());
                for p in [root + right * w, root - right * w + Vec3::Y * h] {
                    assert!((p - Vec3::from(aabb.center)).abs().cmple(Vec3::from(aabb.half_extents) + 1e-4).all(), "{p}");
                }
            }
        }
    }
}
