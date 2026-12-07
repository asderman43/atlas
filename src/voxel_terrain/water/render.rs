//! Water rendering: the water field, sphere-traced like Enshrouded's.
//!
//! The sim's cells are turned into a **field**: per cell, the signed vertical
//! distance `s` from the cell's centre up to the water surface above it, in
//! cell heights, clamped to [-1, 1]. Interpolated between cell centres, `s`
//! is linear in height through a column, so its zero crossing lands exactly
//! on the level; across columns it blends the levels.
//!
//! `s` is stored as a terrain-style [`Sample`] density (`s > 0` is "solid",
//! i.e. water), eased toward the sim ([`WaterField::advance`]), copied to a
//! 3D texture and sphere-traced per pixel (`super::volume`, `water.wgsl`).
//! The material byte marks the kind of water: [`STILL`] or [`FALLING`].
//!
//! Shorelines (see [`field_value`]): water is (below its level) ∩ (open
//! space grown into the rock). Cells the sim calls dry carry their wet
//! neighbours' surface on into the shore and the floor, so the traced
//! surface always ends inside terrain, and the edge you see is exactly where
//! the terrain's depth cuts it. Waterfalls run on into the rock behind them
//! the same way.

use std::collections::HashSet;

use bevy::{
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    tasks::{ComputeTaskPool, ParallelSlice, TaskPool},
    render::{
        mesh::MeshVertexBufferLayoutRef,
        render_resource::{AsBindGroup, Face, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError},
    },
};

use super::{cells::WaterCells, sim::FULL};
use crate::voxel_terrain::isosurface::{Material as Mat, Sample};

pub use uniform::WaterUniform;

/// Material byte of standing water.
pub const STILL: Mat = Mat::Grass;
/// Material byte of falling water.
pub const FALLING: Mat = Mat::Dirt;
/// The same two under a ceiling (in a cave): drawn dark.
pub const STILL_DARK: Mat = Mat::Sand;
pub const FALLING_DARK: Mat = Mat::Stone;

/// Whether a field sample's material is falling water.
pub fn is_falling(m: Mat) -> bool {
    m == FALLING || m == FALLING_DARK
}

/// Whether a field sample's material is under the sky (lit).
pub fn is_lit(m: Mat) -> bool {
    m == STILL || m == FALLING
}

// The ShaderType derive emits a size-check function nothing calls; keep the
// allow scoped to it.
#[allow(dead_code)]
mod uniform {
    use bevy::{math::Vec4, render::render_resource::ShaderType};

    /// Uniforms for `water.wgsl`.
    #[derive(Clone, Copy, Debug, ShaderType)]
    pub struct WaterUniform {
        /// Direction *towards* the sun, xyz.
        pub sun: Vec4,
        /// Distance fog colour, matching the camera's.
        pub fog_colour: Vec4,
        /// x = fog start, y = fog end.
        pub fog: Vec4,
        /// The field's size in cells, xyz.
        pub dims: Vec4,
        /// x = when the current blend from the previous field to the
        /// current one started (`globals.time`), y = 1 / its length.
        pub blend: Vec4,
        /// The field's cell 0 in the world (the window's origin), xyz.
        pub origin: Vec4,
        /// x = the pass ([`super::WaterPass`]), as `water.wgsl` numbers it;
        /// y = the sea's level (where its sheet's hole is cut).
        pub mode: Vec4,
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct WaterMaterial {
    #[uniform(0)]
    pub uniform: WaterUniform,
    /// The field ([`super::volume::field_image`]).
    #[texture(1, dimension = "3d")]
    #[sampler(2)]
    pub field: Handle<Image>,
    /// The field before the last update, blended toward `field` over
    /// [`BLEND_SECS`] (sampled with `field`'s sampler).
    #[texture(3, dimension = "3d")]
    pub previous: Handle<Image>,
    /// The water camera's output, for [`WaterPass::Composite`].
    #[texture(4)]
    pub hit: Option<Handle<Image>>,
    /// What this instance draws.
    pub pass: WaterPass,
}

/// The ways the water is drawn (`water.wgsl`'s `mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterPass {
    /// The brick boxes, traced and shaded at full resolution.
    Boxes = 0,
    /// The under-water overlay ([`underwater_overlay`]).
    Overlay = 1,
    /// The brick boxes in the water camera, at reduced resolution: only
    /// where each pixel's ray meets the surface.
    Hit = 2,
    /// A screen-covering triangle in the main view that shades what the
    /// water camera found, at full resolution.
    Composite = 3,
}

impl WaterMaterial {
    /// This material for another pass (same field, same uniforms).
    pub fn for_pass(&self, pass: WaterPass, hit: Option<Handle<Image>>) -> Self {
        let mut m = self.clone();
        m.pass = pass;
        m.uniform.mode.x = pass as u32 as f32;
        m.hit = hit;
        m
    }
}

impl Material for WaterMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/water.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/water.wgsl".into()
    }

    /// The brick boxes blend. The overlay is opaque and reads the view's
    /// transmission texture, which puts it in Bevy's transmissive pass, after
    /// the terrain and before the boxes: it fogs the terrain it sees through
    /// water itself, and its being there makes Bevy copy the opaque scene
    /// each frame, which the boxes then sample for refraction and
    /// reflections of the terrain.
    /// The water camera's pass writes hits, nearest first, nothing blended.
    fn alpha_mode(&self) -> AlphaMode {
        match self.pass {
            WaterPass::Overlay | WaterPass::Hit => AlphaMode::Opaque,
            WaterPass::Boxes | WaterPass::Composite => AlphaMode::Blend,
        }
    }

    /// Not the water camera's: it draws nothing else, and has no copy.
    fn reads_view_transmission_texture(&self) -> bool {
        self.pass != WaterPass::Hit
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            super::volume::ATTRIBUTE_BRICK.at_shader_location(1),
        ])?];
        // Brick boxes are drawn by their back faces: each traces its own
        // stretch of the ray, and the camera may be inside one.
        descriptor.primitive.cull_mode = Some(Face::Front);
        Ok(())
    }
}

/// Builds the water material over the field texture `field` of `dims`.
pub fn water_material(sun: Vec3, fog: (Color, f32, f32), field: Handle<Image>, previous: Handle<Image>, dims: UVec3) -> WaterMaterial {
    let c = fog.0.to_linear();
    WaterMaterial {
        uniform: WaterUniform {
            // w: the daylight the plain colour is lit by (`render/daylight.rs`).
            sun: sun.normalize().extend(1.0),
            fog_colour: Vec4::new(c.red, c.green, c.blue, 1.0),
            fog: Vec4::new(fog.1, fog.2, 0.0, 0.0),
            dims: dims.as_vec3().extend(0.0),
            blend: Vec4::new(0.0, 1.0 / BLEND_SECS, 0.0, 0.0),
            origin: Vec4::ZERO,
            mode: Vec4::new(0.0, crate::voxel_terrain::world::generator::SEA_LEVEL, 0.0, 0.0),
        },
        field,
        previous,
        hit: None,
        pass: WaterPass::Boxes,
    }
}

/// How long the shader takes to blend from the previous field to the
/// current one: the interval between field updates, so the water moves
/// continuously and arrives as the next update comes.
pub const BLEND_SECS: f32 = 0.1;

impl WaterMaterial {
    /// Starts a blend at `now` (`Time::elapsed_secs_wrapped`, which is the
    /// shader's `globals.time`).
    pub fn start_blend(&mut self, now: f32) {
        self.uniform.blend.x = now;
    }
}

/// Brick attribute that marks the overlay's vertices (`water.wgsl` checks
/// `brick.x < -1e8`).
const OVERLAY_BRICK: f32 = -1.0e9;

/// The under-water overlay: one triangle covering the screen (positions are
/// clip-space xy). Per pixel, where the near plane is in water, `water.wgsl`
/// redraws the terrain fogged by the ray's length through the water, at the
/// terrain's depth. Per pixel, so a camera at the waterline sees both halves
/// right. Wound clockwise: the material culls front faces.
pub fn underwater_overlay() -> Mesh {
    use bevy::render::{mesh::{Indices, PrimitiveTopology}, render_asset::RenderAssetUsages};
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[-1.0f32, -1.0, 0.0], [-1.0, 3.0, 0.0], [3.0, -1.0, 0.0]]);
    mesh.insert_attribute(super::volume::ATTRIBUTE_BRICK, vec![[OVERLAY_BRICK, 0.0, 0.0]; 3]);
    mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
    mesh
}

/// A stream cell's `s`: narrower than the cell, thicker with more flow.
/// Neighbours sit at -1, so the zero crossing is `s / (s + 1)` of a cell
/// from the centre.
fn stream_value(flow: u32) -> f32 {
    0.08 + 0.4 * (flow as f32 / STREAM_FULL).min(1.0).sqrt()
}

/// Flow, in units per tick, at which a stream is drawn at full width.
const STREAM_FULL: f32 = FULL as f32 / 3.0;

/// Smoothed flow at which a cell counts as a stream.
const STREAM_MIN: u32 = 8;

/// Standing (not falling) water: the level, or `None`.
fn standing(cells: &WaterCells, c: IVec3) -> Option<f32> {
    let c = inside(cells, c)?;
    if is_stream(cells, c) {
        return None;
    }
    cells.level(c)
}

fn inside(cells: &WaterCells, c: IVec3) -> Option<UVec3> {
    let d = cells.dims().as_ivec3();
    (c.cmpge(IVec3::ZERO).all() && c.cmplt(d).all()).then(|| c.as_uvec3())
}

/// A dry cell a waterfall runs through ([`WaterCells::stream`]).
fn is_stream(cells: &WaterCells, c: UVec3) -> bool {
    cells.stream(c) >= STREAM_MIN && cells.level(c).is_none()
}

/// `s` of a wet cell, or of a dry one from the cell below only.
fn base(cells: &WaterCells, c: IVec3) -> f32 {
    let Some(u) = inside(cells, c) else { return -1.0 };
    if is_stream(cells, u) {
        return stream_value(cells.stream(u));
    }
    if let Some(l) = cells.level(u) {
        if l >= 0.999 {
            if let Some(above) = standing(cells, c + IVec3::Y) {
                return (0.5 + above).min(1.0);
            }
            if inside(cells, c + IVec3::Y).is_some_and(|a| is_stream(cells, a)) {
                return 1.0;
            }
        }
        return l - 0.5;
    }
    // Dry, open, above a surface: continue the surface's slope upward.
    if cells.is_open(u) {
        if let Some(lb) = standing(cells, c - IVec3::Y) {
            return (lb - 1.5).max(-1.0);
        }
    }
    -1.0
}

/// Horizontal neighbours, edges and corners.
const AROUND: [IVec3; 8] = [
    IVec3::new(1, 0, 0),
    IVec3::new(-1, 0, 0),
    IVec3::new(0, 0, 1),
    IVec3::new(0, 0, -1),
    IVec3::new(1, 0, 1),
    IVec3::new(1, 0, -1),
    IVec3::new(-1, 0, 1),
    IVec3::new(-1, 0, -1),
];

/// `s` with a dry cell taking the highest standing surface beside it.
///
/// This is a CSG trick: water is (below its level) ∩ (open space grown by
/// [`SHORE_REACH`] cells). A dry cell next to standing water carries the
/// water's value, and so does a solid cell one further in, when the cell
/// between is solid too. The surface then always ends inside rock, and the
/// shore the player sees is where the terrain mesh cuts the water plane,
/// whatever the mesher did with the terrain's vertices (QEF, snap). Growing
/// only through solid cells keeps it from leaking through a thin wall into
/// a dry room beyond.
///
/// With `streams`, waterfalls count too: rock beside a stream takes its
/// value (the sheet runs on into the cliff), and a dry gap inside a fall is
/// closed. Without, only standing water: what the ground under a pool
/// follows ([`field_value`]).
fn sided(cells: &WaterCells, c: IVec3, streams: bool) -> f32 {
    let s = base(cells, c);
    let Some(u) = inside(cells, c) else { return s };
    let mut best = s;
    let solid = !cells.is_open(u);
    // A gap inside a waterfall (streams on two sides, or above and below)
    // is closed, or it shows as a hole through the sheet. Wet cells too: a
    // thin film the fall runs over (a lip, a ledge pool) has its surface
    // low in the cell, under the sheet on either side.
    if streams && !solid && !is_stream(cells, u) {
        let stream = |p: IVec3| inside(cells, p).filter(|&n| is_stream(cells, n)).map(|n| stream_value(cells.stream(n)));
        let (mut count, mut thinnest) = (0, f32::MAX);
        for &d in &AROUND[..4] {
            if let Some(v) = stream(c + d) {
                count += 1;
                thinnest = thinnest.min(v);
            }
        }
        let closed = match (stream(c + IVec3::Y), stream(c - IVec3::Y)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            _ if count >= 2 => Some(thinnest),
            _ => None,
        };
        if let Some(v) = closed {
            best = best.max(v);
        }
    }
    if cells.level(u).is_some() {
        return best;
    }
    for d in AROUND {
        // A waterfall down a cliff: the sheet runs on into the rock behind
        // it, so it lies against the cliff instead of hanging in front.
        if streams && solid && d.x * d.z == 0 {
            if let Some(n) = inside(cells, c + d).filter(|&n| is_stream(cells, n)) {
                best = best.max(stream_value(cells.stream(n)));
            }
        }
        if standing(cells, c + d).is_some() {
            best = best.max(base(cells, c + d));
        } else if solid && inside(cells, c + d).is_some_and(|n| !cells.is_open(n)) {
            for far in 2..=SHORE_REACH {
                let f = c + d * far;
                if standing(cells, f).is_some() {
                    best = best.max(base(cells, f));
                    break;
                }
                if inside(cells, f).is_none_or(|n| cells.is_open(n)) {
                    break;
                }
            }
        }
    }
    best
}

/// How far, in cells, a water surface runs on into the ground at its shore.
/// More than the largest distance the terrain mesh can sit from its density
/// crossings (under a cell), so the terrain always covers the surface's end.
const SHORE_REACH: i32 = 2;

/// The field value of cell `c`, in [-1, 1].
///
/// - Standing water: `level - 0.5`; a full cell under more water
///   `0.5 + level above`.
/// - A stream: [`stream_value`].
/// - Dry and open above a surface: `level below - 1.5`, so the crossing
///   between the two centres is the level, not lower.
/// - Dry beside standing water (a shore cell), up to [`SHORE_REACH`] into
///   solid rock: the neighbour's value, so the surface runs on into the
///   terrain, which hides it ([`sided`]).
/// - Rock beside a waterfall, a dry gap inside one: the stream's value.
/// - Dry under standing water or shore (ground under a pool): one more than
///   the cell above, so a shallow layer's crossing isn't dragged down into
///   the floor.
pub fn field_value(cells: &WaterCells, c: IVec3) -> f32 {
    let s = sided(cells, c, true);
    let Some(u) = inside(cells, c) else { return s };
    if cells.level(u).is_some() {
        return s;
    }
    let above = sided(cells, c + IVec3::Y, false);
    if above > -1.0 && !inside(cells, c + IVec3::Y).is_some_and(|a| is_stream(cells, a)) {
        s.max((above + 1.0).min(1.0))
    } else {
        s
    }
}

/// The field sample of one cell: density from `s`, and the kind of water.
pub fn sample(cells: &WaterCells, c: UVec3) -> Sample {
    let s = field_value(cells, c.as_ivec3());
    let d = ((s * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
    let falling = near_stream(cells, c.as_ivec3());
    let m = match (falling, near_sky(cells, c.as_ivec3())) {
        (true, true) => FALLING,
        (false, true) => STILL,
        (true, false) => FALLING_DARK,
        (false, false) => STILL_DARK,
    };
    Sample::new(d, m)
}

/// Whether cell `c` or an open neighbour beside it is open to the sky
/// ([`WaterCells::is_sky`]): water at a cave mouth stays lit. Rock takes
/// the light of the open cells round it (above and below too), since the
/// shore overlap carries the surface into it. Beyond the window's sides and
/// top is sky (unknown, and lit is the safe guess); below its floor, rock.
fn near_sky(cells: &WaterCells, c: IVec3) -> bool {
    let at = |p: IVec3| match inside(cells, p) {
        Some(u) => cells.is_open(u) && cells.is_sky(u),
        None => p.y >= 0,
    };
    let solid = inside(cells, c).is_some_and(|u| !cells.is_open(u));
    at(c) || AROUND.iter().any(|&d| at(c + d)) || (solid && (at(c + IVec3::Y) || at(c - IVec3::Y)))
}

/// Whether cell `c` is a stream or touches one (sideways, corners
/// included, above or below). Water there is shaded as falling: the little
/// pools on the ledges of a cascade and the splash where a fall lands are
/// white water, not still water between falls. The rock cells a fall runs
/// on into ([`sided`]) get it too, so the material is even across the
/// sheet.
fn near_stream(cells: &WaterCells, c: IVec3) -> bool {
    // Flowing films too ([`WaterCells::is_flowing`]): a cascade down a
    // slope is a film a tenth of a cell deep, under the terrain's bumps
    // (QEF corners, the snap) but where they dip; drawn as falling water,
    // it runs on over them, one ribbon instead of blue patches.
    let at = |p: IVec3| inside(cells, p).is_some_and(|u| is_stream(cells, u) || cells.is_flowing(u));
    at(c) || at(c + IVec3::Y) || at(c - IVec3::Y) || AROUND.iter().any(|&d| at(c + d))
}

/// The whole water field, one [`Sample`] per water cell, laid out like the
/// terrain so it cuts into the same chunks.
#[derive(Resource, Clone, Debug)]
pub struct WaterField {
    dims: UVec3,
    /// What is drawn at the end of the current blend.
    samples: Vec<Sample>,
    /// What was drawn at its start: `samples` before the last
    /// [`Self::advance`]. The shader blends from one to the other over an
    /// update interval, so surfaces move continuously, not in steps.
    previous: Vec<Sample>,
    /// The samples the last [`Self::advance`] changed: where `previous`
    /// differs from `samples`.
    last_changed: Vec<u32>,
    /// What the sim says; `samples` eases toward it ([`Self::advance`]).
    target: Vec<Sample>,
    /// Cells whose sample hasn't reached its target.
    easing: HashSet<u32>,
    /// Samples changed by [`Self::advance`] since [`Self::take_changed`].
    changed: Vec<u32>,
    /// Per sample, the last [`Self::retarget`] pass that visited it, so a
    /// pass visits each sample once without sorting.
    visited: Vec<u32>,
    pass: u32,
}

impl WaterField {
    pub fn build(cells: &WaterCells) -> Self {
        let d = cells.dims();
        let di = d.as_ivec3();
        let n = (d.x * d.y * d.z) as usize;
        // A cell's sample reads cells up to REACH sideways and -1..=2
        // vertically; with no water or stream in that window it is dry air.
        // Most of the world is, so only the cells near water are sampled.
        let mut near = vec![false; n];
        let r = SHORE_REACH;
        for z in 0..d.z {
            for y in 0..d.y {
                for x in 0..d.x {
                    let c = UVec3::new(x, y, z);
                    if cells.level(c).is_none() && cells.stream(c) == 0 {
                        continue;
                    }
                    let c = c.as_ivec3();
                    for dz in -r..=r {
                        for dy in -2..=1 {
                            for dx in -r..=r {
                                let m = c + IVec3::new(dx, dy, dz);
                                if m.cmpge(IVec3::ZERO).all() && m.cmplt(di).all() {
                                    near[(m.x + di.x * (m.y + di.y * m.z)) as usize] = true;
                                }
                            }
                        }
                    }
                }
            }
        }
        let air = Sample::new(0, STILL);
        let samples: Vec<Sample> = (0..n)
            .map(|i| {
                if !near[i] {
                    return air;
                }
                let i = i as u32;
                sample(cells, UVec3::new(i % d.x, (i / d.x) % d.y, i / (d.x * d.y)))
            })
            .collect();
        WaterField { dims: d, target: samples.clone(), previous: samples.clone(), last_changed: Vec::new(), visited: vec![0; samples.len()], samples, easing: HashSet::new(), changed: Vec::new(), pass: 0 }
    }

    fn index(&self, c: UVec3) -> usize {
        (c.x + self.dims.x * (c.y + self.dims.y * c.z)) as usize
    }

    pub fn dims(&self) -> UVec3 {
        self.dims
    }

    /// The samples [`Self::advance`] changed since the last call (flat
    /// indices), for the GPU copy.
    pub fn take_changed(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.changed)
    }

    pub fn get(&self, c: UVec3) -> Sample {
        self.samples[self.index(c)]
    }

    /// The sample as it was before the last [`Self::advance`].
    pub fn get_previous(&self, c: UVec3) -> Sample {
        self.previous[self.index(c)]
    }

    /// The samples where the previous field differs from the current one.
    pub fn last_changed(&self) -> &[u32] {
        &self.last_changed
    }

    /// The field as `water.wgsl` reads it at world position `p`: hardware
    /// trilinear filtering of the texture (texel centres at cell centres,
    /// clamped at the edge), decoded to `s` (> 0 in water).
    pub fn value_at(&self, p: Vec3) -> f32 {
        self.trilinear(&self.samples, p)
    }

    /// The field as drawn a fraction `f` of the way through the blend from
    /// before the last [`Self::advance`] to after it, as `water.wgsl` mixes
    /// its two textures.
    pub fn value_between(&self, p: Vec3, f: f32) -> f32 {
        let (a, b) = (self.trilinear(&self.previous, p), self.trilinear(&self.samples, p));
        a + (b - a) * f.clamp(0.0, 1.0)
    }

    fn trilinear(&self, samples: &[Sample], p: Vec3) -> f32 {
        let d = self.dims.as_ivec3();
        let q = p - Vec3::splat(0.5);
        let i = q.floor().as_ivec3();
        let f = q - q.floor();
        let mut v = 0.0;
        for k in 0..8 {
            let o = IVec3::new(k & 1, (k >> 1) & 1, (k >> 2) & 1);
            let c = (i + o).clamp(IVec3::ZERO, d - IVec3::ONE).as_uvec3();
            let w = Vec3::select(o.cmpeq(IVec3::ONE), f, Vec3::ONE - f);
            v += w.x * w.y * w.z * samples[self.index(c)].density() as f32;
        }
        (v - 127.5) / 127.5
    }

    /// Recomputes the field's targets around `changed` (flat cell indices
    /// whose water changed) and moves the field all the way to them.
    pub fn update(&mut self, cells: &WaterCells, changed: &[u32]) {
        self.retarget(cells, changed);
        self.advance(u8::MAX);
    }

    /// Recomputes the field's targets around `changed`, without moving the
    /// field: [`Self::advance`] eases it there.
    pub fn retarget(&mut self, cells: &WaterCells, changed: &[u32]) {
        let d = self.dims;
        let di = d.as_ivec3();
        // A sample reads cells up to SHORE_REACH away sideways and -1..=2
        // vertically (see `build`), so a change reaches the samples up to
        // SHORE_REACH sideways and -2..=1 vertically from it.
        let r = SHORE_REACH;
        self.pass = self.pass.wrapping_add(1);
        if self.pass == 0 {
            self.visited.fill(0);
            self.pass = 1;
        }
        let mut redo: Vec<u32> = Vec::with_capacity(changed.len() * 32);
        for &i in changed {
            let c = UVec3::new(i % d.x, (i / d.x) % d.y, i / (d.x * d.y)).as_ivec3();
            for dz in -r..=r {
                for dy in -2..=1 {
                    for dx in -r..=r {
                        let n = c + IVec3::new(dx, dy, dz);
                        if n.cmpge(IVec3::ZERO).all() && n.cmplt(di).all() {
                            let k = (n.x + di.x * (n.y + di.y * n.z)) as usize;
                            if self.visited[k] != self.pass {
                                self.visited[k] = self.pass;
                                redo.push(k as u32);
                            }
                        }
                    }
                }
            }
        }
        // Sampling is the cost (a few hundred cells change per update, each
        // touching a hundred samples): spread it over the compute threads.
        let pool = ComputeTaskPool::get_or_init(TaskPool::default);
        let new = redo.par_chunk_map(pool, 2048, |_, chunk| {
            chunk.iter().map(|&i| sample(cells, UVec3::new(i % d.x, (i / d.x) % d.y, i / (d.x * d.y)))).collect::<Vec<_>>()
        });
        for (&i, s) in redo.iter().zip(new.into_iter().flatten()) {
            self.target[i as usize] = s;
            if self.samples[i as usize] != s {
                self.easing.insert(i);
            }
        }
    }

    /// Moves every easing sample's density at most `step` toward its target
    /// (its material at once). Enshrouded does the same with its SDF bricks:
    /// the sim updates in steps, and a surface that jumped a step at a time
    /// would pop. The samples it changes are collected for
    /// [`Self::take_changed`].
    pub fn advance(&mut self, step: u8) {
        // `previous` becomes what was drawn up to now.
        for &i in &self.last_changed {
            self.previous[i as usize] = self.samples[i as usize];
        }
        self.last_changed.clear();
        let mut done = Vec::new();
        for &i in &self.easing {
            let k = i as usize;
            self.last_changed.push(i);
            let (now, want) = (self.samples[k].density(), self.target[k].density());
            let next = if want > now { now.saturating_add(step).min(want) } else { now.saturating_sub(step).max(want) };
            self.samples[k] = Sample::new(next, self.target[k].material());
            self.changed.push(i);
            if self.samples[k] == self.target[k] {
                done.push(i);
            }
        }
        for i in done {
            self.easing.remove(&i);
        }
    }

    /// Whether any sample is still easing toward its target.
    pub fn is_easing(&self) -> bool {
        !self.easing.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::water::sim::{WaterParams, WaterSim};

    /// Linear interpolation of the field down a column, as between sample
    /// centres in the mesh.
    fn surface_in_column(cells: &WaterCells, x: i32, z: i32) -> Option<f32> {
        let ny = cells.dims().y as i32;
        for y in (0..ny - 1).rev() {
            let lo = field_value(cells, IVec3::new(x, y, z));
            let hi = field_value(cells, IVec3::new(x, y + 1, z));
            if lo > 0.0 && hi <= 0.0 {
                return Some(y as f32 + 0.5 + lo / (lo - hi));
            }
        }
        None
    }

    /// One column of water `depth` cells deep standing on solid ground at
    /// y = 0, in a 3×h×3 world.
    fn column(depth: f32, h: u32) -> WaterCells {
        let mut sim = WaterSim::new(UVec3::new(3, h, 3));
        sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        for z in 0..3 {
            for x in 0..3 {
                sim.set_rooms(x, z, &[(FULL, h * FULL)]);
            }
        }
        sim.add(UVec3::new(1, 1, 1), (depth * FULL as f32) as u32);
        let mut cells = WaterCells::from_sim(&sim);
        for z in 0..3 {
            for x in 0..3 {
                cells.set_open(UVec3::new(x, 0, z), false);
            }
        }
        cells
    }

    #[test]
    fn the_field_crosses_zero_at_the_level() {
        for depth in [0.25, 0.5, 1.33, 2.7] {
            let cells = column(depth, 8);
            let want = 1.0 + depth;
            let got = surface_in_column(&cells, 1, 1).expect("no surface");
            assert!((got - want).abs() < 0.02, "{depth} deep: surface at {got}, want {want}");
        }
    }

    #[test]
    fn water_under_a_ceiling_is_dark_and_under_the_sky_lit() {
        // A cave (y 1..3) under rock (3..5), open sky above; water in the
        // cave and, in the second world, in the open.
        let h = 8;
        let world = |cave: bool| {
            let mut sim = WaterSim::new(UVec3::new(5, h, 5));
            sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
            for z in 0..5 {
                for x in 0..5 {
                    sim.set_rooms(x, z, &[(FULL, 3 * FULL), (5 * FULL, h * FULL)]);
                }
            }
            let y = if cave { 1 } else { 5 };
            sim.add(UVec3::new(2, y, 2), FULL);
            WaterCells::from_sim(&sim)
        };
        let cave = world(true);
        assert!(!is_lit(sample(&cave, UVec3::new(2, 1, 2)).material()), "cave water lit");
        assert!(!is_lit(sample(&cave, UVec3::new(1, 1, 2)).material()), "cave shore lit");
        // The rock under the cave and between it and the sky: dark below,
        // lit only where it borders the open room.
        assert!(!is_lit(sample(&cave, UVec3::new(2, 0, 2)).material()), "cave floor lit");
        assert!(is_lit(sample(&cave, UVec3::new(2, 4, 2)).material()), "rock under the sky dark");
        let open = world(false);
        assert!(is_lit(sample(&open, UVec3::new(2, 5, 2)).material()), "open water dark");
    }

    #[test]
    fn a_shallow_layer_still_has_a_surface() {
        let cells = column(0.2, 6);
        let got = surface_in_column(&cells, 1, 1).expect("no surface");
        assert!((got - 1.2).abs() < 0.02, "surface at {got}");
    }

    #[test]
    fn a_dry_neighbour_continues_the_surface() {
        let cells = column(0.6, 6);
        let wet = field_value(&cells, IVec3::new(1, 1, 1));
        assert_eq!(field_value(&cells, IVec3::new(0, 1, 1)), wet);
        assert_eq!(field_value(&cells, IVec3::new(1, 1, 0)), wet);
        let far = WaterCells::new(UVec3::new(3, 6, 3));
        assert_eq!(field_value(&far, IVec3::new(0, 2, 0)), -1.0);
    }

    #[test]
    fn a_waterfall_is_a_stream_down_to_the_pool() {
        let mut cells = WaterCells::new(UVec3::new(3, 10, 3));
        let c = UVec3::new(1, 0, 1);
        cells.set_level(c, Some(0.5));
        for y in 1..8 {
            cells.set_stream(UVec3::new(1, y, 1), 200);
        }
        for y in 1..8u32 {
            let s = field_value(&cells, IVec3::new(1, y as i32, 1));
            assert!(s > 0.0, "gap in the stream at {y}: {s}");
            assert!(is_falling(sample(&cells, UVec3::new(1, y, 1)).material()));
        }
        // The pool where it lands is splash, shaded as falling.
        assert!(is_falling(sample(&cells, c).material()));
        assert!(field_value(&cells, IVec3::new(0, 4, 1)) <= 0.0, "the stream is too wide");
    }

    /// Standing water one cell deep at y = 1 in column x = 1 of an 8×4×3
    /// world; the rest dry and open.
    fn pool_by_rock() -> WaterCells {
        let mut cells = WaterCells::new(UVec3::new(8, 4, 3));
        cells.set_level(UVec3::new(1, 1, 1), Some(0.6));
        cells
    }

    #[test]
    fn a_shore_runs_two_cells_into_solid_rock() {
        let mut cells = pool_by_rock();
        for x in 2..8 {
            cells.set_open(UVec3::new(x, 1, 1), false);
        }
        let wet = field_value(&cells, IVec3::new(1, 1, 1));
        assert_eq!(field_value(&cells, IVec3::new(2, 1, 1)), wet);
        assert_eq!(field_value(&cells, IVec3::new(3, 1, 1)), wet);
        assert_eq!(field_value(&cells, IVec3::new(4, 1, 1)), -1.0, "ran on past SHORE_REACH");
    }

    #[test]
    fn a_shore_does_not_leak_through_a_thin_wall() {
        // One solid cell, then an open (dry) one: a cave beyond the wall.
        let mut cells = pool_by_rock();
        cells.set_open(UVec3::new(2, 1, 1), false);
        assert!(field_value(&cells, IVec3::new(2, 1, 1)) > 0.0);
        assert_eq!(field_value(&cells, IVec3::new(3, 1, 1)), -1.0, "water leaked into the cave");
        // Nor around a corner through open space.
        assert_eq!(field_value(&cells, IVec3::new(3, 1, 2)), -1.0);
    }

    #[test]
    fn a_waterfall_runs_into_the_rock_behind_it() {
        let mut cells = WaterCells::new(UVec3::new(4, 6, 3));
        for y in 0..6 {
            cells.set_stream(UVec3::new(1, y, 1), 200);
            cells.set_open(UVec3::new(2, y, 1), false);
        }
        let s = field_value(&cells, IVec3::new(1, 3, 1));
        assert_eq!(field_value(&cells, IVec3::new(2, 3, 1)), s);
        // Open air in front stays air.
        assert!(field_value(&cells, IVec3::new(0, 3, 1)) <= 0.0);
    }

    #[test]
    fn a_dry_gap_inside_a_waterfall_is_closed() {
        let mut cells = WaterCells::new(UVec3::new(5, 6, 3));
        for y in 0..6 {
            cells.set_stream(UVec3::new(1, y, 1), 200);
            cells.set_stream(UVec3::new(3, y, 1), 200);
        }
        // Between two streams sideways.
        assert!(field_value(&cells, IVec3::new(2, 3, 1)) > 0.0, "hole between streams");
        // Between a stream above and below.
        cells.set_stream(UVec3::new(1, 3, 1), 0);
        assert!(field_value(&cells, IVec3::new(1, 3, 1)) > 0.0, "gap in a stream");
    }

    /// The demo world's spring, run for 3000 ticks (150 s): every 100
    /// ticks, no cell between two stream cells (sideways, or above and
    /// below) is dry in the field. Such a cell is a hole through the sheet.
    #[test]
    fn the_demo_waterfall_has_no_holes() {
        use crate::voxel_terrain::{
            demo::WORLD_CHUNKS,
            water::sim::{Source, FULL},
            world::{generator::{WorldGen, SEA_LEVEL}, terrain::Terrain},
        };
        let generator = WorldGen::default();
        let mut terrain = Terrain::new(WORLD_CHUNKS);
        generator.generate(&mut terrain);
        let mut sim = WaterSim::for_terrain(&terrain);
        let max = sim.dims() - UVec3::ONE;
        sim.flood_below(SEA_LEVEL, UVec3::new(1, 0, 1), UVec3::new(max.x - 1, max.y, max.z - 1));
        sim.sources.push(Source { cell: generator.spring_cell(&terrain).min(max), rate: FULL / 3 });
        let mut checked = 0;
        for tick in 1..=3000 {
            sim.step();
            if tick % 100 != 0 {
                continue;
            }
            let cells = WaterCells::from_sim(&sim);
            let d = cells.dims().as_ivec3();
            let stream = |c: IVec3| inside(&cells, c).is_some_and(|u| is_stream(&cells, u));
            for z in 1..d.z - 1 {
                for y in 1..d.y - 1 {
                    for x in 1..d.x - 1 {
                        let c = IVec3::new(x, y, z);
                        let u = c.as_uvec3();
                        if stream(c) || !cells.is_open(u) {
                            continue;
                        }
                        let between = [IVec3::X, IVec3::Z, IVec3::Y].iter().any(|&a| stream(c + a) && stream(c - a));
                        if between {
                            checked += 1;
                            assert!(field_value(&cells, c) > 0.0, "hole at {c} after {tick} ticks (level {:?})", cells.level(u));
                        }
                    }
                }
            }
        }
        assert!(checked > 0, "the spring made no waterfall to check");
    }

    /// A cascade down a slope is a thin film on the move: shaded as falling
    /// water, so the trace draws it over the terrain's bumps (`SKIN`), not
    /// in patches where they dip under it. Still films stay still.
    #[test]
    fn a_flowing_film_is_drawn_as_falling() {
        let mut cells = WaterCells::new(UVec3::new(3, 4, 3));
        let c = UVec3::new(1, 1, 1);
        cells.set_level(c, Some(0.1));
        assert!(!is_falling(sample(&cells, c).material()));
        cells.set_flowing(c, true);
        assert!(is_falling(sample(&cells, c).material()));
        // And the ground under it, which holds the field's crossing.
        assert!(is_falling(sample(&cells, c - UVec3::Y).material()));
    }

    /// A thin film the fall runs over (a lip, a ledge pool) has its surface
    /// low in its cell: without closing, the sheet breaks there.
    #[test]
    fn a_thin_film_inside_a_waterfall_is_closed() {
        let mut cells = WaterCells::new(UVec3::new(5, 6, 3));
        for y in 0..6 {
            cells.set_stream(UVec3::new(1, y, 1), 200);
            cells.set_stream(UVec3::new(3, y, 1), 200);
        }
        cells.set_level(UVec3::new(2, 3, 1), Some(0.1));
        assert!(field_value(&cells, IVec3::new(2, 3, 1)) > 0.0, "film between streams");
        // Only inside a fall: the same film on its own stays a film.
        let mut alone = WaterCells::new(UVec3::new(5, 6, 3));
        alone.set_level(UVec3::new(2, 3, 1), Some(0.1));
        assert!(field_value(&alone, IVec3::new(2, 3, 1)) < 0.0);
    }

    /// `build` skips cells far from water; what it skips is what sampling
    /// them gives.
    #[test]
    fn building_matches_sampling_every_cell() {
        let mut sim = WaterSim::new(UVec3::new(14, 10, 14));
        sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        for z in 0..14 {
            for x in 0..14 {
                // A floor at y = 1, a wall at x = 9.
                let rooms: &[(u32, u32)] = if x == 9 { &[] } else { &[(FULL, 10 * FULL)] };
                sim.set_rooms(x, z, rooms);
            }
        }
        sim.add(UVec3::new(4, 3, 4), 6 * FULL);
        for _ in 0..30 {
            sim.step();
        }
        let mut cells = WaterCells::from_sim(&sim);
        cells.set_stream(UVec3::new(10, 6, 5), 200);
        cells.set_stream(UVec3::new(10, 5, 5), 200);
        let field = WaterField::build(&cells);
        for z in 0..14 {
            for y in 0..10 {
                for x in 0..14 {
                    let c = UVec3::new(x, y, z);
                    assert_eq!(field.get(c), sample(&cells, c), "at {c}");
                }
            }
        }
    }

    #[test]
    fn incremental_updates_match_a_rebuild() {
        let mut sim = WaterSim::new(UVec3::new(20, 12, 20));
        sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        for z in 0..20 {
            for x in 0..20 {
                sim.set_rooms(x, z, &[(FULL, 12 * FULL)]);
            }
        }
        sim.add(UVec3::new(8, 5, 8), 3 * FULL);
        let mut cells = WaterCells::from_sim(&sim);
        let mut field = WaterField::build(&cells);
        let mut columns = Vec::new();
        for _ in 0..40 {
            columns.extend(sim.step());
        }
        sim.add(UVec3::new(3, 9, 14), FULL);
        columns.push(sim.column_index(3, 14) as u32);
        columns.sort_unstable();
        columns.dedup();
        let changed = cells.update(&sim, &columns);
        field.update(&cells, &changed);
        assert!(!field.take_changed().is_empty());
        assert_eq!(format!("{cells:?}"), format!("{:?}", WaterCells::from_sim(&sim)));
        assert_eq!(field.samples, WaterField::build(&cells).samples);
    }

    fn traced(field: &WaterField, p: Vec3) -> f32 {
        field.value_at(p)
    }

    /// Where a vertical ray down through `xz` first enters water, by
    /// bisection between samples, as the shader refines its hit.
    fn traced_surface(field: &WaterField, x: f32, z: f32) -> Option<f32> {
        let top = field.dims().y as f32;
        let mut y = top;
        while y > 0.0 {
            let next = y - 0.05;
            if traced(field, Vec3::new(x, next, z)) > 0.0 {
                let (mut lo, mut hi) = (next, y);
                for _ in 0..20 {
                    let m = 0.5 * (lo + hi);
                    if traced(field, Vec3::new(x, m, z)) > 0.0 { lo = m } else { hi = m }
                }
                return Some(0.5 * (lo + hi));
            }
            y = next;
        }
        None
    }

    #[test]
    fn a_traced_pool_is_flat_at_its_level() {
        // A 6×6 pool 0.6 deep on a floor at y = 1 (cells 3..9): the surface
        // is at world y = 1.6.
        let mut cells = WaterCells::new(UVec3::new(12, 8, 12));
        for z in 0..12 {
            for x in 0..12 {
                cells.set_open(UVec3::new(x, 0, z), false);
            }
        }
        for z in 3..9 {
            for x in 3..9 {
                cells.set_level(UVec3::new(x, 1, z), Some(0.6));
            }
        }
        let field = WaterField::build(&cells);
        for k in 0..=12 {
            let x = 4.0 + 4.0 * k as f32 / 12.0;
            for z in [4.0, 5.3, 6.5, 7.9] {
                let y = traced_surface(&field, x, z).expect("no surface");
                assert!((y - 1.6).abs() < 0.01, "surface at {y} over ({x}, {z})");
            }
        }
        // Over dry ground outside it, nothing.
        assert_eq!(traced_surface(&field, 0.6, 0.6), None);
    }
}
