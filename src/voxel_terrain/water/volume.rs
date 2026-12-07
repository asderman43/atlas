//! The water field on the GPU, drawn the way Enshrouded draws its water: a
//! field in a 3D texture, sphere-traced per pixel inside boxes ("bricks")
//! that hold the surface.
//!
//! - **Texture.** One texel per field sample, `Rgba8Unorm`: R the density
//!   (`s` from [`super::render::field_value`]), G 1 on falling water, B 1
//!   under the sky (0 in caves: drawn dark). Its
//!   texel centres are the cell centres, so world position `p` samples at
//!   `p / dims` with hardware trilinear filtering.
//! - **Uploads.** When samples change, only a box around them is written
//!   ([`WaterVolume::queue`]), straight into the GPU texture in the render
//!   world, not through the asset (which would re-upload all of it).
//! - **Blending.** A second texture holds the field before the last update:
//!   the GPU copies the current texture into it just before writing the new
//!   samples, and the shader blends from one to the other over the update
//!   interval, so surfaces move continuously instead of in steps.
//! - **Bricks.** The world is cut into [`BRICK`]³ boxes; a brick is drawn
//!   when the samples its box reads hold both water and air
//!   ([`brick_active`], kept in [`WaterBricks`]). Boxes are grouped into one
//!   mesh per [`REGION`]³, rebuilt only when one of its bricks turns on or
//!   off.
//!   The shader draws a box's back faces and traces only that box's stretch
//!   of the ray, so the camera can be inside a box and the bricks along a
//!   ray each trace their own part.

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageSampler, ImageSamplerDescriptor, ImageAddressMode, ImageFilterMode},
    prelude::*,
    render::{
        mesh::{Indices, MeshVertexAttribute, PrimitiveTopology},
        render_asset::RenderAssets,
        render_resource::{CommandEncoderDescriptor, Extent3d, Origin3d, VertexFormat, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect, TextureDimension, TextureFormat, TextureUsages},
        renderer::{RenderDevice, RenderQueue},
        texture::GpuImage,
        Extract, Render, RenderApp, RenderSet,
    },
};

use std::collections::HashSet;

use super::render::{is_falling, is_lit, WaterField};
use crate::voxel_terrain::isosurface::Sample;

/// Edge of a brick, in cells.
pub const BRICK: u32 = 8;
/// Edge of a region (one box mesh), in cells.
pub const REGION: u32 = 64;
const BRICKS_PER_REGION: u32 = REGION / BRICK;

/// Per vertex of a brick box: the brick's min corner, in cells. The shader
/// must know which box a fragment belongs to exactly; working it out from
/// the fragment's position picks a neighbour along an edge, and that
/// neighbour's surface gets drawn twice (a line of pixels).
pub const ATTRIBUTE_BRICK: MeshVertexAttribute = MeshVertexAttribute::new("WaterBrick", 0x5754_4252, VertexFormat::Float32x3);

/// A sample's texel: density, falling, lit (under the sky), unused.
fn texel(s: Sample) -> [u8; 4] {
    let m = s.material();
    [s.density(), if is_falling(m) { 255 } else { 0 }, if is_lit(m) { 255 } else { 0 }, 0]
}

/// The whole field as a 3D texture.
pub fn field_image(field: &WaterField) -> Image {
    let d = field.dims();
    let mut data = Vec::with_capacity((d.x * d.y * d.z * 4) as usize);
    for z in 0..d.z {
        for y in 0..d.y {
            for x in 0..d.x {
                data.extend(texel(field.get(UVec3::new(x, y, z))));
            }
        }
    }
    let mut image = Image::new(
        Extent3d { width: d.x, height: d.y, depth_or_array_layers: d.z },
        TextureDimension::D3,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    // The current field is copied into the previous one on the GPU.
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Nearest,
        ..default()
    });
    image
}

/// A texture like `image` without its data, to be filled on the GPU
/// ([`WaterVolume::copy_next_frame`]): no second copy of the field to make
/// or upload.
pub fn blank_like(image: &Image) -> Image {
    let mut blank = Image { data: None, ..default() };
    blank.texture_descriptor = image.texture_descriptor.clone();
    blank.sampler = image.sampler.clone();
    blank.asset_usage = image.asset_usage;
    blank
}

/// A box of texels to write: origin, size, bytes (x fastest, then y, z).
#[derive(Clone, Debug)]
struct Upload {
    origin: UVec3,
    size: UVec3,
    data: Vec<u8>,
}

/// The field's textures, and the writes waiting for the render world.
#[derive(Resource, Default)]
pub struct WaterVolume {
    pub image: Handle<Image>,
    /// The field before the last update.
    pub previous: Handle<Image>,
    pending: Vec<Upload>,
    /// Bring `previous` up to `image` before the pending writes.
    copy: bool,
    /// The whole texture: `previous` is new ([`Self::copy_next_frame`]).
    full: bool,
}

impl WaterVolume {
    pub fn new(image: Handle<Image>, previous: Handle<Image>) -> Self {
        WaterVolume { image, previous, pending: Vec::new(), copy: false, full: false }
    }

    /// Copies the current texture into the previous one on the GPU this
    /// frame, with nothing else written.
    pub fn copy_next_frame(&mut self) {
        self.copy = true;
        self.full = true;
    }

    /// Queues the samples `changed` (flat indices) for upload: one box per
    /// region around the ones in it. The texture as it was is copied to the
    /// previous one first.
    pub fn queue(&mut self, field: &WaterField, changed: &[u32]) {
        self.copy = true;
        let d = field.dims();
        let mut boxes: std::collections::HashMap<UVec3, (UVec3, UVec3)> = Default::default();
        for &i in changed {
            let c = UVec3::new(i % d.x, (i / d.x) % d.y, i / (d.x * d.y));
            let b = boxes.entry(c / REGION).or_insert((c, c));
            b.0 = b.0.min(c);
            b.1 = b.1.max(c);
        }
        for (lo, hi) in boxes.into_values() {
            let size = hi - lo + UVec3::ONE;
            let mut data = Vec::with_capacity((size.x * size.y * size.z * 4) as usize);
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        data.extend(texel(field.get(UVec3::new(x, y, z))));
                    }
                }
            }
            self.pending.push(Upload { origin: lo, size, data });
        }
    }
}

/// The render world's copy of the pending writes.
#[derive(Resource, Default)]
struct RenderWaterVolume {
    image: AssetId<Image>,
    previous: AssetId<Image>,
    pending: Vec<Upload>,
    copy: bool,
    full: bool,
    /// The boxes the last writes went to: there only does `previous`
    /// differ from the texture, so only they are copied before the next
    /// writes (the whole field is 29 MB, at up to 10 updates a second).
    last: Vec<(UVec3, UVec3)>,
}

/// Sets up the texture writes.
pub struct WaterVolumePlugin;

impl Plugin for WaterVolumePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WaterVolume>();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<RenderWaterVolume>()
            .add_systems(ExtractSchedule, extract_uploads)
            .add_systems(Render, write_uploads.in_set(RenderSet::PrepareResources));
    }
}

fn extract_uploads(main: Extract<Option<Res<WaterVolume>>>, mut render: ResMut<RenderWaterVolume>) {
    let Some(volume) = main.as_ref() else { return };
    if render.image != volume.image.id() || render.previous != volume.previous.id() {
        // New textures: the boxes written before were to the old ones.
        render.last.clear();
    }
    render.image = volume.image.id();
    render.previous = volume.previous.id();
    // `Extract` is read-only: the main world clears its queue after the
    // frame (`clear_uploads`); here they are only copied.
    render.pending.extend(volume.pending.iter().cloned());
    render.copy |= volume.copy;
    render.full |= volume.full;
}

/// Main world, at the start of a frame: the writes queued last frame went
/// to the render world when it was extracted.
pub fn clear_uploads(mut volume: ResMut<WaterVolume>) {
    volume.pending.clear();
    volume.copy = false;
    volume.full = false;
}

fn write_uploads(mut volume: ResMut<RenderWaterVolume>, images: Res<RenderAssets<GpuImage>>, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    if volume.pending.is_empty() && !volume.copy {
        return;
    }
    // Before the textures exist the writes wait: they are newer than the
    // data they will be created with.
    let (Some(gpu), Some(previous)) = (images.get(volume.image), images.get(volume.previous)) else { return };
    if std::mem::take(&mut volume.copy) {
        // Submitted now, so it runs before the writes below, which wgpu
        // applies at the start of the next submit.
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor { label: Some("water field to previous") });
        if std::mem::take(&mut volume.full) {
            encoder.copy_texture_to_texture(gpu.texture.as_image_copy(), previous.texture.as_image_copy(), gpu.size);
        } else {
            for &(origin, size) in &volume.last {
                let origin = Origin3d { x: origin.x, y: origin.y, z: origin.z };
                encoder.copy_texture_to_texture(
                    TexelCopyTextureInfo { texture: &gpu.texture, mip_level: 0, origin, aspect: TextureAspect::All },
                    TexelCopyTextureInfo { texture: &previous.texture, mip_level: 0, origin, aspect: TextureAspect::All },
                    Extent3d { width: size.x, height: size.y, depth_or_array_layers: size.z },
                );
            }
        }
        queue.submit([encoder.finish()]);
        volume.last.clear();
    }
    let volume = &mut *volume;
    for u in volume.pending.drain(..) {
        volume.last.push((u.origin, u.size));
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &gpu.texture,
                mip_level: 0,
                origin: Origin3d { x: u.origin.x, y: u.origin.y, z: u.origin.z },
                aspect: TextureAspect::All,
            },
            &u.data,
            TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(u.size.x * 4), rows_per_image: Some(u.size.y) },
            Extent3d { width: u.size.x, height: u.size.y, depth_or_array_layers: u.size.z },
        );
    }
}

/// Whether brick `b` holds part of the surface: of the samples trilinear
/// filtering reads anywhere in its box (one more on each side, clamped to
/// the field as the sampler clamps), some are water and some are not.
pub fn brick_active(field: &WaterField, b: UVec3) -> bool {
    brick_mixed(field.dims(), b, |c| field.get(c))
}

fn brick_mixed(dims: UVec3, b: UVec3, get: impl Fn(UVec3) -> Sample) -> bool {
    let d = dims.as_ivec3();
    let lo = (b * BRICK).as_ivec3() - IVec3::ONE;
    let (mut wet, mut dry) = (false, false);
    for z in lo.z..lo.z + BRICK as i32 + 2 {
        for y in lo.y..lo.y + BRICK as i32 + 2 {
            for x in lo.x..lo.x + BRICK as i32 + 2 {
                let c = IVec3::new(x, y, z).clamp(IVec3::ZERO, d - IVec3::ONE).as_uvec3();
                if get(c).is_solid() {
                    wet = true;
                } else {
                    dry = true;
                }
                if wet && dry {
                    return true;
                }
            }
        }
    }
    false
}

/// Bricks per axis for a field of `dims`.
fn brick_dims(dims: UVec3) -> UVec3 {
    dims.map(|v| v.div_ceil(BRICK))
}

/// Regions per axis for a field of `dims`.
pub fn region_dims(dims: UVec3) -> UVec3 {
    brick_dims(dims).map(|v| v.div_ceil(BRICKS_PER_REGION))
}

/// The bricks whose boxes read any of the samples `changed` (flat indices).
fn bricks_of(dims: UVec3, changed: &[u32]) -> HashSet<UVec3> {
    let bd = brick_dims(dims);
    let mut out = HashSet::new();
    for &i in changed {
        let c = UVec3::new(i % dims.x, (i / dims.x) % dims.y, i / (dims.x * dims.y));
        // Brick b reads samples b·8 - 1 ..= b·8 + 8 (matches `reading` in
        // the tests).
        let lo = c.map(|v| v.saturating_sub(BRICK).div_ceil(BRICK));
        let hi = c.map(|v| (v + 1) / BRICK).min(bd - UVec3::ONE);
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    out.insert(UVec3::new(x, y, z));
                }
            }
        }
    }
    out
}

/// Which bricks hold surface ([`brick_active`]), kept up to date as the
/// field changes, so only bricks near a change are rechecked and a region's
/// boxes are rebuilt only when one of its bricks turns on or off: a level
/// moving inside its bricks rebuilds nothing.
///
/// A box is drawn while either the current field or the previous one has
/// surface in it, since the shader blends between them.
#[derive(Resource, Clone, Debug)]
pub struct WaterBricks {
    dims: UVec3,
    /// Holds surface in the current field.
    active: Vec<bool>,
    /// Holds surface in the previous field ([`WaterField::get_previous`]).
    before: Vec<bool>,
}

impl WaterBricks {
    pub fn build(field: &WaterField) -> Self {
        let dims = brick_dims(field.dims());
        let mut active = Vec::with_capacity((dims.x * dims.y * dims.z) as usize);
        for z in 0..dims.z {
            for y in 0..dims.y {
                for x in 0..dims.x {
                    active.push(brick_active(field, UVec3::new(x, y, z)));
                }
            }
        }
        WaterBricks { dims, before: active.clone(), active }
    }

    fn shown(&self, k: usize) -> bool {
        self.active[k] || self.before[k]
    }

    fn index(&self, b: UVec3) -> usize {
        (b.x + self.dims.x * (b.y + self.dims.y * b.z)) as usize
    }

    /// After a [`WaterField::advance`] that changed the samples `changed`:
    /// what was current is now previous, and the bricks reading a changed
    /// sample are rechecked. Returns the regions where a box appeared or
    /// went.
    pub fn update(&mut self, field: &WaterField, changed: &[u32]) -> HashSet<UVec3> {
        let mut regions = HashSet::new();
        let shown_before: Vec<bool> = (0..self.active.len()).map(|k| self.shown(k)).collect();
        self.before.copy_from_slice(&self.active);
        for b in bricks_of(field.dims(), changed) {
            let k = self.index(b);
            self.active[k] = brick_active(field, b);
        }
        for (k, &was) in shown_before.iter().enumerate() {
            if self.shown(k) != was {
                let k = k as u32;
                let b = UVec3::new(k % self.dims.x, (k / self.dims.x) % self.dims.y, k / (self.dims.x * self.dims.y));
                regions.insert(b / BRICKS_PER_REGION);
            }
        }
        regions
    }

    /// Region `r`'s boxes, one per active brick, in world space, wound
    /// outward; `None` when it has none.
    pub fn region_mesh(&self, r: UVec3) -> Option<Mesh> {
        let lo = r * BRICKS_PER_REGION;
        let hi = (lo + UVec3::splat(BRICKS_PER_REGION)).min(self.dims);
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut bricks: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    let b = UVec3::new(x, y, z);
                    if self.shown(self.index(b)) {
                        let min = (b * BRICK).as_vec3();
                        push_box(&mut positions, &mut indices, min, BRICK as f32);
                        bricks.resize(positions.len(), min.to_array());
                    }
                }
            }
        }
        if indices.is_empty() {
            return None;
        }
        Some(
            Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                .with_inserted_attribute(ATTRIBUTE_BRICK, bricks)
                .with_inserted_indices(Indices::U32(indices)),
        )
    }
}

/// Appends a cube from `min`, edge `size`, each face wound counter-clockwise
/// seen from outside.
fn push_box(positions: &mut Vec<[f32; 3]>, indices: &mut Vec<u32>, min: Vec3, size: f32) {
    let base = positions.len() as u32;
    for i in 0..8u32 {
        let o = Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32);
        positions.push((min + o * size).to_array());
    }
    // Corner index: x bit 0, y bit 1, z bit 2.
    const FACES: [[u32; 4]; 6] = [
        [0, 4, 6, 2], // -x
        [1, 3, 7, 5], // +x
        [0, 1, 5, 4], // -y
        [2, 6, 7, 3], // +y
        [0, 2, 3, 1], // -z
        [4, 5, 7, 6], // +z
    ];
    for f in FACES {
        indices.extend([f[0], f[1], f[2], f[0], f[2], f[3]].map(|k| base + k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every face of a box is wound counter-clockwise from outside: its
    /// normal by the right-hand rule points away from the centre.
    #[test]
    fn box_faces_wind_outward() {
        let (mut p, mut idx) = (Vec::new(), Vec::new());
        push_box(&mut p, &mut idx, Vec3::ZERO, 2.0);
        let centre = Vec3::ONE;
        for t in idx.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|k| Vec3::from(p[k as usize]));
            let n = (b - a).cross(c - a);
            assert!(n.dot((a + b + c) / 3.0 - centre) > 0.0, "inward triangle {t:?}");
        }
    }

    /// The samples hardware trilinear filtering reads at world position
    /// `p`, per axis: texel centres at `i + 0.5`, clamped to the edge.
    fn reads(p: f32, n: u32) -> [u32; 2] {
        let i = (p - 0.5).floor() as i32;
        [i.clamp(0, n as i32 - 1) as u32, (i + 1).clamp(0, n as i32 - 1) as u32]
    }

    /// The bricks [`brick_active`] counts as reading sample `i` on one axis.
    fn reading(i: u32, n: u32) -> std::ops::RangeInclusive<u32> {
        let bricks = n.div_ceil(BRICK);
        let lo = i.saturating_sub(BRICK).div_ceil(BRICK);
        let hi = ((i + 1) / BRICK).min(bricks - 1);
        lo..=hi
    }

    /// Everything a point inside a brick's box samples is among the samples
    /// `brick_active` looks at, so a surface can't sit in an inactive brick;
    /// and `regions_of`'s brick range is exactly the bricks that read a
    /// sample.
    #[test]
    fn a_brick_sees_every_sample_its_box_reads() {
        let n: u32 = 21;
        for b in 0..n.div_ceil(BRICK) {
            let lo = b as i32 * BRICK as i32 - 1;
            let hi = lo + BRICK as i32 + 1;
            for k in 0..=800 {
                let p = (b * BRICK) as f32 + BRICK as f32 * k as f32 / 800.0;
                for i in reads(p, n) {
                    let clamped = (lo.max(0) as u32)..=(hi.min(n as i32 - 1) as u32);
                    assert!(clamped.contains(&i), "brick {b} at {p} reads sample {i} outside {clamped:?}");
                    assert!(reading(i, n).contains(&b), "sample {i} doesn't mark brick {b}");
                }
            }
        }
    }

    #[test]
    fn the_bricks_reading_a_sample_are_rechecked() {
        let dims = UVec3::new(130, 20, 130);
        // Sample 64 is read by bricks 7 (55..=64) and 8 (63..=72).
        let i = 64 + dims.x * (5 + dims.y * 3);
        let b = bricks_of(dims, &[i]);
        assert!(b.contains(&UVec3::new(7, 0, 0)) && b.contains(&UVec3::new(8, 0, 0)), "{b:?}");
        assert_eq!(b.len(), 2);
    }

    /// Updating the flags after a change gives what building them afresh
    /// does, and names the regions whose flags flipped.
    #[test]
    fn brick_updates_match_a_rebuild() {
        use crate::voxel_terrain::water::{cells::WaterCells, sim::{WaterParams, WaterSim, FULL}};
        let mut sim = WaterSim::new(UVec3::new(40, 12, 40));
        sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        for z in 0..40 {
            for x in 0..40 {
                sim.set_rooms(x, z, &[(FULL, 12 * FULL)]);
            }
        }
        let mut cells = WaterCells::from_sim(&sim);
        let mut field = WaterField::build(&cells);
        let mut bricks = WaterBricks::build(&field);
        assert!(bricks.active.iter().all(|a| !a), "a dry world has no surface");
        sim.add(UVec3::new(20, 4, 20), 5 * FULL);
        let columns: Vec<u32> = (0..40 * 40).collect();
        let changed = cells.update(&sim, &columns);
        field.update(&cells, &changed);
        let samples = field.take_changed();
        let regions = bricks.update(&field, &samples);
        assert_eq!(bricks.active, WaterBricks::build(&field).active);
        assert!(regions.contains(&UVec3::ZERO), "{regions:?}");
        // The previous field's bricks are still drawn: the shader blends
        // from it. Here it was dry, so they are the current ones.
        let previous = (0..bricks.active.len()).all(|k| !bricks.before[k]);
        assert!(previous, "the previous field was dry");
    }

    /// A brick whose water goes stays drawn while the shader blends it out,
    /// and goes at the next update.
    #[test]
    fn a_drained_brick_is_drawn_for_one_more_blend() {
        use crate::voxel_terrain::water::{cells::WaterCells, sim::WaterSim};
        let dims = UVec3::new(16, 8, 16);
        let sim = WaterSim::new(dims);
        let mut wet = WaterCells::from_sim(&sim);
        let mut dry = wet.clone();
        for z in 0..16 {
            for x in 0..16 {
                for y in 0..8 {
                    wet.set_open(UVec3::new(x, y, z), true);
                    dry.set_open(UVec3::new(x, y, z), true);
                }
                wet.set_level(UVec3::new(x, 2, z), Some(0.5));
            }
        }
        let all: Vec<u32> = (0..dims.x * dims.y * dims.z).collect();
        let mut field = WaterField::build(&wet);
        let mut bricks = WaterBricks::build(&field);
        let b = UVec3::new(0, 0, 0);
        assert!(bricks.region_mesh(UVec3::ZERO).is_some());
        // Drained: the blend runs from wet to dry, so the box stays.
        field.update(&dry, &all);
        let changed = field.take_changed();
        bricks.update(&field, &changed);
        let k = bricks.index(b);
        assert!(!bricks.active[k] && bricks.before[k]);
        assert!(bricks.region_mesh(UVec3::ZERO).is_some(), "box gone mid-blend");
        // The next update: dry to dry, the box goes.
        field.update(&dry, &all);
        let changed = field.take_changed();
        let regions = bricks.update(&field, &changed);
        assert!(bricks.region_mesh(UVec3::ZERO).is_none(), "box stays after the blend");
        assert!(regions.contains(&UVec3::ZERO));
    }
}
