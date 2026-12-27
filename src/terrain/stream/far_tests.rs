//! The far cache in the game's build.

use std::{path::PathBuf, time::{Duration, Instant}};

use atlas_mesh::transition::ALL_FACES;
use atlas_voxel::{Material, Sample};
use atlas_world::{edits::EditStore, lod::Window, terrain::{Terrain, CHUNK}};

use super::*;
use crate::terrain::stream::{build_mesh, Built, TerrainLod};

/// A world with a cache in a folder of its own, and a far node in it with trees.
struct World {
    lod: TerrainLod,
    cache: Arc<FarCache>,
    dir: PathBuf,
    key: NodeKey,
}

impl World {
    fn new(name: &str) -> World {
        IoTaskPool::get_or_init(Default::default);
        let dir = std::env::temp_dir().join(format!("atlas-far-game-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let gen = WorldGen::default();
        let mut lod = TerrainLod::new(gen, Window::at_origin(atlas_world::generator::WINDOW_CHUNKS), Handle::default());
        let cache = Arc::new(FarCache::new(dir.clone(), lod.gen.seed, "0123456789abcdef"));
        lod.far_cache = Some(cache.clone());
        World { lod, cache, dir, key: NodeKey { level: 4, index: IVec3::ZERO } }
    }

    fn build(&self, edits: &EditStore) -> Built {
        let terrain = Terrain::new(atlas_world::generator::WINDOW_CHUNKS);
        let source = self.lod.source(self.key, &terrain, edits);
        build_mesh(self.key, &self.lod.gen, source, &BoundsCache::default(), ALL_FACES, &self.lod.felled, None, 1)
    }

    /// Waits for the write's task.
    fn saved(&self) -> FarChunk {
        let started = Instant::now();
        loop {
            if let Some(chunk) = self.cache.read(self.key) {
                return chunk;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "{:?} was never written", self.key);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Every part of a build that is drawn or kept.
fn drawn(built: &Built) -> String {
    let parts: Vec<_> = built.parts.iter().map(|p| (p.triangles, p.bytes, p.aabb)).collect();
    let groups: Vec<_> = built.groups.iter().map(|g| (g.group.clone(), g.triangles, g.aabb)).collect();
    let faces = match &built.faces {
        Faces::Outlines(o) => format!("{o:?}"),
        Faces::Rock => "rock".into(),
        Faces::Open => "open".into(),
        Faces::Unknown => "unknown".into(),
    };
    format!("{parts:?} {groups:?} {:?} {faces}", built.bounds)
}

#[test]
fn a_far_node_read_from_disk_is_as_it_was_made() {
    let world = World::new("same");
    let made = world.build(&EditStore::default());
    assert!(matches!(world.saved(), FarChunk::Surface(s) if !s.trees.is_empty()), "no surface with trees: proves little");
    assert_eq!(drawn(&world.build(&EditStore::default())), drawn(&made));
    std::fs::remove_dir_all(world.dir).unwrap();
}

#[test]
fn a_felled_tree_stays_felled_from_the_cache() {
    let mut world = World::new("felled");
    let whole = world.build(&EditStore::default());
    let FarChunk::Surface(saved) = world.saved() else { panic!("no surface") };
    let tree = saved.trees[0];
    assert!(world.lod.felled.insert(tree.cell));
    let without = world.build(&EditStore::default());
    let triangles = |b: &Built| b.groups.iter().map(|g| g.triangles).sum::<usize>();
    assert!(triangles(&without) < triangles(&whole), "the tree is still drawn");
    assert_eq!(world.saved(), FarChunk::Surface(saved), "saved unfelled, as before");
    std::fs::remove_dir_all(world.dir).unwrap();
}

/// Neither written nor read: the saved chunk stays that of the land nobody changed.
#[test]
fn an_edited_node_leaves_no_file_and_reads_none() {
    let world = World::new("edited");
    let mut edits = EditStore::default();
    // A block of rock in the air over it, on its samples.
    let at = world.key.min() + world.key.step() * IVec3::new(20, CHUNK as i32 - 12, 20);
    for i in 0..4 * 4 * 4 {
        edits.set(at + world.key.step() * IVec3::new(i % 4, i / 4 % 4, i / 16), Sample::new(250, Material::Stone));
    }
    let edited = world.build(&edits);
    assert!(!world.dir.exists(), "an edited node was written");
    let untouched = world.build(&EditStore::default());
    world.saved();
    assert_ne!(drawn(&edited), drawn(&untouched), "the edit doesn't show");
    assert_eq!(drawn(&world.build(&edits)), drawn(&edited), "read from disk, not built with its edit");
    std::fs::remove_dir_all(world.dir).unwrap();
}

/// Edits outside the node change its light only from toward the sun.
#[test]
fn edits_toward_the_sun_keep_a_node_off_the_cache_and_others_dont() {
    let world = World::new("sunward");
    let terrain = Terrain::new(atlas_world::generator::WINDOW_CHUNKS);
    let origin = world.key.sample_origin();
    let across = CHUNK as i32 * world.key.step();
    let store = |at: IVec3| {
        let mut edits = EditStore::default();
        edits.set(at, Sample::new(250, Material::Stone));
        edits
    };
    let sunward = store(origin + IVec3::new(-100, 100, across + 100));
    assert!(world.lod.source(world.key, &terrain, &sunward).disk.is_none(), "edited 100 toward the sun");
    world.build(&sunward);
    assert!(!world.dir.exists(), "a node lit by an edit was written");
    for down in [IVec3::new(across + 200, 100, 0), IVec3::new(0, 100, -200), IVec3::new(-200, 100, 0)] {
        assert!(world.lod.source(world.key, &terrain, &store(origin + down)).disk.is_some(), "an edit at {down} doesn't reach");
    }
    world.build(&store(origin + IVec3::new(across + 200, 100, 0)));
    world.saved();
    std::fs::remove_dir_all(world.dir).unwrap();
}
