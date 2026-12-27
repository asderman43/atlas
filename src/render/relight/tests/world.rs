//! The game's terrain streamed onto a real graphics card without a window, for the test beside.

use std::time::{Duration, Instant};

use atlas_voxel::{Material, S_MAX};
use atlas_world::{edits::EditStore, generator::WorldGen, lod::{NodeKey, Window}, terrain::{brush, Terrain}};
use bevy::{
    app::PluginsState,
    prelude::*,
    render::{
        diagnostic::RenderDiagnosticsPlugin,
        mesh::allocator::MeshAllocator,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{BufferDescriptor, BufferUsages, CommandEncoderDescriptor, MapMode, PollType},
        renderer::{RenderDevice, RenderQueue},
        RenderApp,
    },
    window::ExitCondition,
    winit::WinitPlugin,
};

use super::super::{card::Card, spread::Lights, RelightPlugin, Support};
use crate::{
    render::light::torches::Torches,
    terrain::{stream::{stream_terrain, TerrainLod}, window::{build_window, remesh_dirty_chunks, DirtyChunks, WORLD_CHUNKS}},
    visibility::{cull_terrain, Culling},
};

/// The game's terrain with a card and no window; `None` without a card.
pub(super) fn app() -> Option<App> {
    let made = std::panic::catch_unwind(|| {
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
                .set(AssetPlugin { file_path: crate::asset_path(), ..default() })
                .disable::<WinitPlugin>()
                .disable::<PipelinedRenderingPlugin>(),
        );
        app
    });
    let mut app = match made {
        Ok(app) => app,
        Err(e) => {
            let why = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            assert!(std::env::var_os("ATLAS_NEED_GPU").is_none(), "no graphics card: {why}");
            eprintln!("SKIPPED: relighting was not tested, as there is no graphics card here ({why})");
            return None;
        }
    };
    app.add_plugins((RenderDiagnosticsPlugin, RelightPlugin))
        .init_resource::<DirtyChunks>()
        .init_resource::<Culling>()
        .init_resource::<Torches>()
        .add_systems(Update, (remesh_dirty_chunks, stream_terrain, cull_terrain).chain());
    while app.plugins_state() == PluginsState::Adding {
        std::thread::sleep(Duration::from_millis(1));
    }
    app.finish();
    app.cleanup();
    Some(app)
}

/// A world with its eye over the ground at `(x, z)`.
pub(super) fn start(app: &mut App, x: f32, z: f32) {
    let gen = WorldGen::default();
    let eye = Vec3::new(x, gen.shape(x, z).height + 40.0, z);
    let window = Window::at_origin(WORLD_CHUNKS);
    let edits = EditStore::default();
    let terrain = build_window(&gen, &edits, window.origin, None);
    let mut lod = TerrainLod::new(gen, window, Handle::default());
    lod.start_all(eye);
    app.insert_resource(lod).insert_resource(terrain).insert_resource(edits);
    app.world_mut().spawn((Camera3d::default(), Transform::from_translation(eye), GlobalTransform::from_translation(eye)));
}

/// Runs frames until all is built and relit.
pub(super) fn rest(app: &mut App, what: &str) {
    let started = Instant::now();
    let mut still = 0;
    while still < 60 {
        app.update();
        let waiting = app.sub_app(RenderApp).world().resource::<Card>().waiting() + app.sub_app(RenderApp).world().resource::<Lights>().waiting();
        let w = app.world();
        let lod = w.resource::<TerrainLod>();
        let (built, wanted) = lod.start_progress();
        let busy = built < wanted || lod.building() > 0 || lod.stale_count() > 0 || lod.remeshing() || !w.resource::<DirtyChunks>().0.is_empty() || !lod.relight.idle() || waiting > 0;
        still = if busy { 0 } else { still + 1 };
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(*w.resource::<Support>(), Support::Card, "{what}: it gave up on the card");
        assert!(started.elapsed() < Duration::from_secs(180), "{what}: never at rest: {built} of {wanted}, {waiting} jobs wait");
    }
}

/// Digs or builds a ball, as the tools do.
pub(super) fn edit(app: &mut App, at: Vec3, radius: f32, dig: bool) {
    let w = app.world_mut();
    let mut terrain = w.remove_resource::<Terrain>().unwrap();
    let origin = terrain.origin();
    let (lo, hi) = brush(&mut terrain, at - origin.as_vec3(), radius, dig, Material::Stone, S_MAX as f32);
    w.resource_mut::<EditStore>().record(&terrain, lo, hi);
    w.insert_resource(terrain);
    let (lo, hi) = (lo + origin, hi + origin);
    w.resource_mut::<DirtyChunks>().0.extend(NodeKey::level_zero_reading(lo, hi));
    w.resource_mut::<TerrainLod>().edited(lo, hi);
}

/// The words of these meshes' vertices, as they are on the card.
pub(super) fn read_back(app: &App, meshes: &[AssetId<Mesh>]) -> Vec<Vec<[u32; 6]>> {
    let world = app.sub_app(RenderApp).world();
    let (allocator, device, queue) = (world.resource::<MeshAllocator>(), world.resource::<RenderDevice>(), world.resource::<RenderQueue>());
    let slices: Vec<_> = meshes.iter().map(|m| allocator.mesh_vertex_slice(m).expect("a mesh on the card")).collect();
    let bytes = |r: &std::ops::Range<u32>| 24 * (r.end - r.start) as u64;
    let size = slices.iter().map(|s| bytes(&s.range)).sum();
    let out = device.create_buffer(&BufferDescriptor { label: None, size, usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
    let mut at = 0;
    for s in &slices {
        encoder.copy_buffer_to_buffer(s.buffer, 24 * s.range.start as u64, &out, at, bytes(&s.range));
        at += bytes(&s.range);
    }
    queue.submit([encoder.finish()]);
    out.slice(..).map_async(MapMode::Read, |r| r.expect("the card's memory read"));
    device.poll(PollType::wait_indefinitely()).expect("the card finishes");
    let data = out.slice(..).get_mapped_range().expect("it is mapped");
    let words: Vec<u32> = data.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
    let mut vertices = words.as_chunks::<6>().0.iter().copied();
    slices.iter().map(|s| vertices.by_ref().take((s.range.end - s.range.start) as usize).collect()).collect()
}
