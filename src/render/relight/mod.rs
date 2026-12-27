//! New sun light in chunks already on the graphics card, written there: a compute pass that
//! rewrites the four bits of `s` in each vertex of a chunk, in Bevy's own vertex buffers
//! (`docs/plans/graphics/lighting.md`, "Relighting after an edit"). No vertex is kept in RAM, and
//! nothing is meshed. So is shade from rock in other chunks, for new chunks before they are drawn.
//!
//! Sky light over the borders of chunks, and torch light, are spread and written by a pass of their
//! own ([`spread`]), for new chunks before they are drawn too.
//!
//! The game says what to do ([`ToCard`], from `terrain/stream/relight.rs`); [`card`] keeps the
//! chunks' solid bits and the edited rock on the card and runs the shader
//! (`assets/shaders/terrain/relight.wesl`). It gives what a build gives, within a step of 15
//! (`tests.rs`, on a real card).
//!
//! A card or shader that can't: [`Support::Rebuild`], and those chunks are built again instead.
//! Light then stops at the borders of chunks, torches' too.

mod card;
mod room;
mod slots;
mod spread;
mod table;
#[cfg(test)]
mod tests;

use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

use atlas_world::{around::Around, edits::bits::ROWS, land::rim::Planes, lod::NodeKey};
use bevy::{
    prelude::*,
    render::{
        mesh::allocator::MeshAllocatorSettings,
        render_resource::{BufferUsages, CachedComputePipelineId, CachedPipelineState, DownlevelFlags, PipelineCache},
        renderer::{RenderAdapter, RenderDevice, RenderGraph, RenderGraphSystems},
        ExtractSchedule, MainWorld, RenderApp, RenderStartup,
    },
    shader::ShaderCacheError,
};

use crate::terrain::stream::{relight::{relight_terrain, relight_trees}, stream_terrain, TerrainLod};

/// Who writes the light of chunks an edit shades but doesn't change.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Support {
    /// Nobody: they keep it until built again.
    #[default]
    None,
    Card,
    /// They are built again, as the card can't.
    Rebuild,
}

/// What the game has for the card, a frame's.
#[derive(Default)]
pub(crate) struct ToCard {
    /// In their order.
    pub(crate) changes: Vec<Change>,
    /// The edits are another world's: drop the bricks, before these.
    pub(crate) forget_edits: bool,
    /// Edited bricks' solid bits.
    pub(crate) bricks: Vec<(IVec3, Box<[u32; ROWS / 2]>)>,
    pub(crate) jobs: Vec<Job>,
    pub(crate) lights: Vec<LightJob>,
}

pub(crate) enum Change {
    /// A chunk was built: its solid samples.
    Solid(NodeKey, Box<[u64]>),
    Gone(NodeKey),
}

/// A mesh whose light is to be written anew: a chunk's ground, or one of its caps.
#[derive(Clone)]
pub(crate) struct Job {
    pub(crate) key: NodeKey,
    pub(crate) mesh: AssetId<Mesh>,
    /// The axis across a cap's face.
    pub(crate) across: Option<usize>,
    /// `C` ([`atlas_world::land::relight::Relit::land`]), shared by the jobs of a footprint.
    pub(crate) land: Arc<[u32]>,
    /// The world box of the edited rock that may shade it.
    pub(crate) rock: Option<(IVec3, IVec3)>,
    /// The shade that comes in from other chunks.
    pub(crate) beyond: Option<Arc<Planes>>,
    /// Take the darker of this and what is there: not all rock is known to the job.
    pub(crate) lowers: bool,
    /// It was never drawn yet: before those that were.
    pub(crate) first: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Light {
    Sky,
    Torch,
}

/// A chunk whose sky or torch light is to be spread and written anew, in all its meshes.
#[derive(Clone)]
pub(crate) struct LightJob {
    pub(crate) key: NodeKey,
    pub(crate) kind: Light,
    /// Each with the axis across a cap's face.
    pub(crate) meshes: Arc<[(AssetId<Mesh>, Option<usize>)]>,
    pub(crate) around: Arc<Around>,
    /// The sample cells of the chunk's buffer that flames are in.
    pub(crate) torches: Vec<IVec3>,
    /// How strongly ambient occlusion takes its sky light.
    pub(crate) occlusion: f32,
    /// It was never drawn yet.
    pub(crate) first: bool,
}

/// Set by the render world when the shader won't do.
#[derive(Resource, Clone, Default)]
struct Failed(Arc<AtomicBool>);

pub struct RelightPlugin;

impl Plugin for RelightPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (relight_terrain, relight_trees).chain().after(stream_terrain).in_set(crate::app::Step::Terrain).run_if(resource_exists::<TerrainLod>));
    }

    /// The device is there by now, and Bevy's vertex buffers aren't yet: they are made after
    /// this, in `RenderStartup`.
    fn finish(&self, app: &mut App) {
        let world = app.world();
        let lacks = match (world.get_resource::<RenderDevice>(), world.get_resource::<RenderAdapter>()) {
            (Some(device), Some(adapter)) => lacks(device, adapter),
            _ => Some("a graphics device"),
        };
        if let Some(what) = lacks.or(crate::dev::exp("norelight").then_some("permission (--experiment norelight)")) {
            warn!("light after an edit and over the borders of chunks: the graphics card lacks {what}; {INSTEAD}");
            app.insert_resource(Support::Rebuild);
            return;
        }
        let failed = Failed::default();
        app.insert_resource(Support::Card).insert_resource(failed.clone()).add_systems(Update, heed_failure.before(relight_terrain));
        let render = app.sub_app_mut(RenderApp);
        render.world_mut().get_resource_or_init::<MeshAllocatorSettings>().extra_buffer_usages |= BufferUsages::STORAGE;
        render
            .insert_resource(failed)
            .init_resource::<card::Card>()
            .init_resource::<spread::Lights>()
            .add_systems(RenderStartup, (card::make_pipeline, spread::make_pipelines))
            .add_systems(ExtractSchedule, take)
            // Meshes are in their buffers by now, and no camera has drawn.
            .add_systems(RenderGraph, (card::relight, spread::light).chain().in_set(RenderGraphSystems::Begin));
    }
}

const INSTEAD: &str = "the chunks it changes are built again instead, each lit by itself alone";

/// What a device lacks to relight, if anything.
fn lacks(device: &RenderDevice, adapter: &RenderAdapter) -> Option<&'static str> {
    let (flags, limits) = (adapter.get_downlevel_capabilities().flags, device.limits());
    [
        (flags.contains(DownlevelFlags::COMPUTE_SHADERS), "compute shaders"),
        (flags.contains(DownlevelFlags::UNRESTRICTED_INDEX_BUFFER | DownlevelFlags::BASE_VERTEX), "shared vertex buffers"),
        (limits.max_storage_buffers_per_shader_stage >= card::STORAGE_BUFFERS, "storage buffers enough"),
        (limits.max_compute_invocations_per_workgroup >= 64, "work groups of 64"),
    ]
    .into_iter()
    .find_map(|(has, what)| (!has).then_some(what))
}

/// Whether a pipeline's shader will never do. One not loaded yet, or whose import isn't, is an
/// error too as Bevy has it, for a frame or more until it tries again.
fn is_broken(cache: &PipelineCache, id: CachedComputePipelineId) -> bool {
    matches!(cache.get_compute_pipeline_state(id), CachedPipelineState::Err(ShaderCacheError::ProcessShaderError(_) | ShaderCacheError::CreateShaderModule(_)))
}

fn heed_failure(failed: Res<Failed>, mut support: ResMut<Support>) {
    if *support == Support::Card && failed.0.load(Ordering::Relaxed) {
        warn!("light after an edit and over the borders of chunks: its shader failed; {INSTEAD}");
        *support = Support::Rebuild;
    }
}

fn take(mut main: ResMut<MainWorld>, mut card: ResMut<card::Card>, mut lights: ResMut<spread::Lights>) {
    if let Some(mut lod) = main.get_resource_mut::<TerrainLod>() {
        let mut out = std::mem::take(&mut lod.bypass_change_detection().relight.out);
        // Those that wait may read chunks that go now.
        card.slots.hold(lights.waiting() > 0);
        lights.take(std::mem::take(&mut out.lights));
        card.take(out);
    }
}
