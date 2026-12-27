//! Far trees as cards (`docs/design/far-trees.md`, step 2): each kind's simplified
//! shape, the one levels 2–3 draw, is baked at start-up into an atlas, seen
//! from [`VIEWS`] directions round it. Past level 3 a tree is one card
//! turned toward the camera about its upright axis (`cards.wesl`), showing
//! the two nearest views blended and lit from the baked normals with its
//! tree's light, so it shades like the mesh it replaces.
//!
//! The bake is a small CPU rasteriser: the shapes are a few dozen flat
//! triangles, so it takes a few milliseconds. It is deterministic and
//! testable, and its mips keep each view's alpha coverage, which mips
//! rendered on the GPU wouldn't.

use bevy::{
    asset::RenderAssetUsages,
    camera::primitives::Aabb,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::{
        render_resource::{
            AsBindGroup, Extent3d, RenderPipelineDescriptor, SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureViewDescriptor,
            TextureViewDimension, VertexFormat,
        },
    },
    shader::ShaderRef,
};

use crate::render::{draw::DrawMode, foliage::trees::{add_tree, Builder, Detail}};
use atlas_world::foliage::{Kind, Tree, TreeLight};

/// Nodes at this level and coarser draw their trees as cards (where
/// `trees.rs` drew one shape per tree).
pub const CARD_LEVEL: u8 = 4;

/// Directions each kind is baked from, evenly round it.
pub const VIEWS: usize = 8;
/// Texels per side of a view. Cards start past level 3 (about 1.4 km),
/// where a tree is 10–20 px tall.
pub const TILE: usize = 64;
/// Samples per texel per axis in the bake: edges come out antialiased.
const SUPER: usize = 4;
/// The kinds, in atlas order (layer = kind × [`VIEWS`] + view).
pub const KINDS: [Kind; 7] = [Kind::Broadleaf, Kind::Conifer, Kind::Birch, Kind::Snag, Kind::Bush, Kind::Cactus, Kind::Acacia];

/// A kind's place in [`KINDS`].
pub fn kind_index(kind: Kind) -> usize {
    KINDS.iter().position(|&k| k == kind).unwrap_or(0)
}

/// The baked views: per layer (kind × [`VIEWS`] + view), mip 0 first, RGBA8.
pub struct Atlas {
    /// Colour (linear, stored as sRGB) and coverage.
    pub albedo: Vec<u8>,
    /// The face normal in card space (x right, y up, z toward the camera),
    /// as `n · ½ + ½`.
    pub normal: Vec<u8>,
    pub mips: u32,
    /// Per kind at scale 1: the card's half width and height. A view's
    /// texels span `−w..w` across and `0..h` up.
    pub extents: [Vec2; KINDS.len()],
}

/// One view's texel before packing: linear colour, coverage, normal.
#[derive(Clone, Copy, Default)]
struct Texel {
    colour: Vec3,
    alpha: f32,
    normal: Vec3,
}

/// A kind's shape as levels 2–3 draw it (`trees.rs` `Detail::Mid`), at scale
/// 1, upright, unturned, untinted, with its root at the origin: triangles,
/// each with its corners' linear colours.
fn shape(kind: Kind) -> Vec<([Vec3; 3], [Vec3; 3])> {
    let tree = Tree { cell: IVec2::ZERO, root: Vec3::ZERO, kind, scale: 1.0, yaw: 0.0, lean: Vec2::ZERO, tint: 0.0, dry: 0.0, autumn: 0.0, light: TreeLight::OPEN };
    let mut b = Builder::default();
    add_tree(&mut b, &tree, Vec3::ZERO, Detail::Mid, 1.0);
    let linear = |c: [u8; 4]| Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32).map(|v| (v / 255.0).powf(2.2));
    b.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| (t.map(|i| b.positions[i as usize]), t.map(|i| linear(b.colors[i as usize]))))
        .collect()
}

/// A kind's card extents: its widest reach from the trunk's axis, and its
/// top (the trunk's foot below the ground is cut).
fn extents(tris: &[([Vec3; 3], [Vec3; 3])]) -> Vec2 {
    let (mut r, mut h) = (0.0f32, 0.0f32);
    for (p, _) in tris {
        for v in p {
            r = r.max(v.xz().length());
            h = h.max(v.y);
        }
    }
    Vec2::new(r * 1.02, h * 1.02)
}

/// One view of a shape: turned so the camera direction at azimuth `a`
/// (from the tree, `(sin a, 0, cos a)` in its frame) points along +z, then
/// drawn looking down −z onto `−e.x..e.x` × `0..e.y`, supersampled.
fn view(tris: &[([Vec3; 3], [Vec3; 3])], a: f32, e: Vec2) -> Vec<Texel> {
    let n = TILE * SUPER;
    let turn = Quat::from_rotation_y(-a);
    let mut depth = vec![f32::NEG_INFINITY; n * n];
    let mut samples = vec![Texel::default(); n * n];
    for (p, c) in tris {
        let q = p.map(|v| turn * v);
        // Samples' centres: x across, y down from the top.
        let s = q.map(|v| Vec2::new((v.x + e.x) / (2.0 * e.x) * n as f32, (e.y - v.y) / e.y * n as f32));
        let mut face = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero();
        // Both sides are drawn: the one facing the camera.
        if face.z < 0.0 {
            face = -face;
        }
        let area = (s[1] - s[0]).perp_dot(s[2] - s[0]);
        if area.abs() < 1e-9 {
            continue;
        }
        let lo = s.iter().fold(Vec2::MAX, |m, v| m.min(*v)).floor().max(Vec2::ZERO);
        let hi = s.iter().fold(Vec2::MIN, |m, v| m.max(*v)).ceil().min(Vec2::splat(n as f32));
        for y in lo.y as usize..hi.y as usize {
            for x in lo.x as usize..hi.x as usize {
                let pt = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w0 = (s[2] - s[1]).perp_dot(pt - s[1]) / area;
                let w1 = (s[0] - s[2]).perp_dot(pt - s[2]) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * q[0].z + w1 * q[1].z + w2 * q[2].z;
                let i = y * n + x;
                if z > depth[i] {
                    depth[i] = z;
                    samples[i] = Texel { colour: c[0] * w0 + c[1] * w1 + c[2] * w2, alpha: 1.0, normal: face };
                }
            }
        }
    }
    // Down to texels: coverage, and the covered samples' mean.
    let mut out = vec![Texel::default(); TILE * TILE];
    for (i, t) in out.iter_mut().enumerate() {
        let (tx, ty) = (i % TILE, i / TILE);
        let mut sum = Texel::default();
        for sy in 0..SUPER {
            for sx in 0..SUPER {
                let s = samples[(ty * SUPER + sy) * n + tx * SUPER + sx];
                sum.colour += s.colour * s.alpha;
                sum.normal += s.normal * s.alpha;
                sum.alpha += s.alpha;
            }
        }
        if sum.alpha > 0.0 {
            *t = Texel { colour: sum.colour / sum.alpha, alpha: sum.alpha / (SUPER * SUPER) as f32, normal: sum.normal.normalize_or_zero() };
        }
    }
    dilate(&mut out, TILE);
    out
}

/// Gives empty texels the colour and normal of a covered neighbour, a few
/// rings out, so filtering at the silhouette doesn't pull in black.
fn dilate(texels: &mut [Texel], size: usize) {
    for _ in 0..4 {
        let before = texels.to_vec();
        for y in 0..size {
            for x in 0..size {
                let i = y * size + x;
                if before[i].alpha > 0.0 || before[i].normal != Vec3::ZERO {
                    continue;
                }
                let mut sum = (Vec3::ZERO, Vec3::ZERO, 0);
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                        continue;
                    }
                    let t = before[ny as usize * size + nx as usize];
                    if t.alpha > 0.0 || t.normal != Vec3::ZERO {
                        sum = (sum.0 + t.colour, sum.1 + t.normal, sum.2 + 1);
                    }
                }
                if sum.2 > 0 {
                    texels[i].colour = sum.0 / sum.2 as f32;
                    texels[i].normal = sum.1.normalize_or_zero();
                }
            }
        }
    }
}

/// The share of texels an alpha test at ½ keeps, with alpha scaled by `s`.
fn coverage(texels: &[Texel], s: f32) -> f32 {
    texels.iter().filter(|t| t.alpha * s >= 0.5).count() as f32 / texels.len() as f32
}

/// The next mip down: alpha-weighted means, then alpha scaled so the alpha
/// test keeps the share of texels it kept at mip 0 (`target`), or a far
/// tree thins to nothing as its mips blur.
fn halve(texels: &[Texel], size: usize, target: f32) -> Vec<Texel> {
    let half = size / 2;
    let mut out: Vec<Texel> = (0..half * half)
        .map(|i| {
            let (x, y) = (i % half * 2, i / half * 2);
            let four = [texels[y * size + x], texels[y * size + x + 1], texels[(y + 1) * size + x], texels[(y + 1) * size + x + 1]];
            let a: f32 = four.iter().map(|t| t.alpha).sum();
            let (c, n) = if a > 0.0 {
                (four.iter().map(|t| t.colour * t.alpha).sum::<Vec3>() / a, four.iter().map(|t| t.normal * t.alpha).sum::<Vec3>())
            } else {
                (four.iter().map(|t| t.colour).sum::<Vec3>() / 4.0, four.iter().map(|t| t.normal).sum::<Vec3>())
            };
            Texel { colour: c, alpha: a / 4.0, normal: n.normalize_or_zero() }
        })
        .collect();
    // Search the scale keeping the coverage (it grows with the scale).
    let (mut lo, mut hi) = (0.25f32, 4.0f32);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if coverage(&out, mid) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    for t in &mut out {
        t.alpha = (t.alpha * hi).min(1.0);
    }
    out
}

/// Bakes every kind from every view, with mips.
pub fn bake() -> Atlas {
    let mips = TILE.ilog2() + 1;
    let (mut albedo, mut normal) = (Vec::new(), Vec::new());
    let mut ext = [Vec2::ZERO; KINDS.len()];
    for (k, &kind) in KINDS.iter().enumerate() {
        let tris = shape(kind);
        let e = extents(&tris);
        ext[k] = e;
        for v in 0..VIEWS {
            let a = v as f32 / VIEWS as f32 * std::f32::consts::TAU;
            let mut level = view(&tris, a, e);
            let target = coverage(&level, 1.0);
            let mut size = TILE;
            loop {
                for t in &level {
                    let c = t.colour.clamp(Vec3::ZERO, Vec3::ONE).powf(1.0 / 2.2) * 255.0;
                    albedo.extend([c.x, c.y, c.z].map(|v| v.round() as u8));
                    albedo.push((t.alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
                    let n = (t.normal * 0.5 + 0.5).clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
                    normal.extend([n.x, n.y, n.z].map(|v| v.round() as u8));
                    normal.push(255);
                }
                if size == 1 {
                    break;
                }
                level = halve(&level, size, target);
                size /= 2;
            }
        }
    }
    Atlas { albedo, normal, mips, extents: ext }
}

/// The atlas's two texture arrays (albedo, normal), mipped, clamped.
pub fn atlas_images(atlas: &Atlas) -> (Image, Image) {
    let make = |data: &[u8], format: TextureFormat| {
        let mut image = Image::new_fill(
            Extent3d { width: TILE as u32, height: TILE as u32, depth_or_array_layers: (KINDS.len() * VIEWS) as u32 },
            TextureDimension::D2,
            &[0, 0, 0, 0],
            format,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.mip_level_count = atlas.mips;
        image.data = Some(data.to_vec());
        image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::ClampToEdge,
            address_mode_v: ImageAddressMode::ClampToEdge,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            ..default()
        });
        image
    };
    (make(&atlas.albedo, TextureFormat::Rgba8UnormSrgb), make(&atlas.normal, TextureFormat::Rgba8Unorm))
}

/// Per card vertex: half width, height (world units), the tree's yaw, and
/// its leaves ([`pack_leaves`]: tint, dryness, autumn).
pub const ATTRIBUTE_CARD: MeshVertexAttribute = MeshVertexAttribute::new("Card", 988_540_201, VertexFormat::Float32x4);
/// Per card vertex: its corner (bits 0–1: x, y), kind (bits 2–4), and its tree's light: the sun
/// (bits 8–15) and the sky (bits 16–23).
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
        let root = (tree.root - origin) * scale;
        let first = positions.len() as u32;
        for c in 0..4u32 {
            positions.push(root.to_array());
            cards.push([w, h, tree.yaw, pack_leaves(tree.tint, tree.dry, tree.autumn)]);
            corners.push(c | (k as u32) << 2 | (tree.light.sun as u32) << 8 | (tree.light.sky as u32) << 16);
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

/// The card material: the atlas in the terrain's light (`cards.wesl`).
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
            if !crate::render::light::lit() {
                d.push("VERTEX_LIGHT".into());
            }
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
    fn the_atlas_holds_every_view_with_its_coverage() {
        let atlas = bake();
        let per_layer: usize = (0..atlas.mips).map(|m| (TILE >> m).pow(2) * 4).sum();
        assert_eq!(atlas.albedo.len(), per_layer * KINDS.len() * VIEWS);
        assert_eq!(atlas.normal.len(), atlas.albedo.len());
        for (k, kind) in KINDS.iter().enumerate() {
            assert!(atlas.extents[k].x > 0.0 && atlas.extents[k].y > 0.0, "{kind:?}");
            for v in 0..VIEWS {
                let layer = &atlas.albedo[(k * VIEWS + v) * per_layer..][..per_layer];
                // Mip 0: the tree covers a fair share, and never the whole tile.
                let kept = |texels: &[u8]| texels.chunks(4).filter(|t| t[3] >= 128).count() as f32 / (texels.len() / 4) as f32;
                let base = kept(&layer[..TILE * TILE * 4]);
                let floor = match kind { Kind::Snag => 0.02, Kind::Acacia | Kind::Cactus => 0.08, _ => 0.15 };
                assert!(base > floor && base < 0.95, "{kind:?} view {v}: {base}");
                // Mip 3 (8 × 8) keeps about the same share: far trees don't
                // thin out.
                let off: usize = (0..3).map(|m| (TILE >> m).pow(2) * 4).sum();
                let m3 = kept(&layer[off..off + (TILE >> 3).pow(2) * 4]);
                assert!((m3 - base).abs() < 0.2, "{kind:?} view {v}: {base} → {m3}");
            }
        }
        // Normals face the camera (z ≥ 0, stored ≥ 128) where covered.
        let base = &atlas.normal[..TILE * TILE * 4];
        let alpha = &atlas.albedo[..TILE * TILE * 4];
        assert!(base.chunks(4).zip(alpha.chunks(4)).filter(|(_, a)| a[3] >= 128).all(|(n, _)| n[2] >= 127));
    }

    #[test]
    fn a_card_is_two_triangles_inside_its_box() {
        let atlas_ext = [Vec2::new(4.0, 9.0); KINDS.len()];
        let trees: Vec<Tree> = (0..3)
            .map(|i| Tree { cell: IVec2::ZERO, root: Vec3::new(100.0 + 7.0 * i as f32, 20.0, 50.0), kind: KINDS[i], scale: 1.0 + 0.1 * i as f32, yaw: i as f32, lean: Vec2::ZERO, tint: 0.0, dry: 0.0, autumn: 0.0, light: TreeLight::OPEN })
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
