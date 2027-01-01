use std::sync::Arc;

use atlas_voxel::{Material, Sample, S_MAX};

use super::*;
use super::files::read_region;
use crate::{
    edits::EditStore,
    generator::WorldGen,
    terrain::{Terrain, CHUNK, CHUNK_UNITS, ORIGIN, STRIDE, VOXEL},
};

#[test]
fn chunks_round_trip_and_compress() {
    let gen = WorldGen::default();
    let c = IVec3::new(1, 0, 2);
    let samples = chunk_samples(&gen, &EditStore::default(), c);
    let blob = encode(&samples);
    assert_eq!(decode(&blob).unwrap(), samples);
    assert!(blob.len() < VOLUME * 2 / 8, "{} bytes", blob.len());
}

/// A saved chunk is used as saved, in place of the generator, even
/// where the generator would make something else: the window and
/// level-0 blocks take it whole, coarse blocks only if it holds edits.
#[test]
fn saved_chunks_are_used_whole() {
    let gen = WorldGen::default();
    let c = IVec3::new(0, 0, 0);
    // Not the generator's: all sand, solid.
    let sand = Sample::new(S_MAX, Material::Sand);
    let blob = |edited| Blob { bytes: encode(&vec![sand; VOLUME]), edited };
    let edits = EditStore::with_saved(ChunkStore::new([(c, blob(false))]));
    assert_eq!(chunk_samples(&gen, &edits, c), vec![sand; VOLUME]);
    let mut t = Terrain::new_at(UVec3::new(2, 1, 1), IVec3::ZERO);
    gen.generate(&mut t);
    edits.apply(&mut t);
    assert_eq!(owned_of(&t, UVec3::ZERO), vec![sand; VOLUME]);
    assert_ne!(owned_of(&t, UVec3::X), vec![sand; VOLUME], "the next chunk is the generator's");

    // A level-0 block: every sample of the chunk in it; a coarse one
    // only the samples marked as edits (here a 20³ box of them).
    let o = IVec3::splat(ORIGIN);
    let (n, step) = (CHUNK, 2 * VOXEL);
    let mask: Vec<bool> = (0..VOLUME).map(|i| i % STRIDE < 20 && i / STRIDE % STRIDE < 20 && i / (STRIDE * STRIDE) < 20).collect();
    let marked = Blob { bytes: encode_edited(&vec![sand; VOLUME], Some(&mask)), edited: true };
    for (edited, coarse_sand) in [(false, 0), (true, 10 * 10 * 10)] {
        let edits = EditStore::with_saved(ChunkStore::new([(c, if edited { marked.clone() } else { blob(false) })]));
        let mut block = vec![Sample::AIR; n * n * n];
        edits.overlay(o, o + n as i32 * VOXEL).lay_over(&mut block, o, n);
        assert_eq!(block.iter().filter(|s| **s == sand).count(), VOLUME);
        let mut coarse = vec![Sample::AIR; n * n * n];
        let overlay = edits.overlay(o, o + n as i32 * step);
        assert_eq!(overlay.lays(step), edited);
        overlay.lay_over_step(&mut coarse, o, n, step);
        assert_eq!(coarse.iter().filter(|s| **s == sand).count(), coarse_sand);
        assert_eq!(edits.any_in(o, o + 1), edited);
    }

    // This session's edits go over the saved chunk.
    let mut edits = EditStore::with_saved(ChunkStore::new([(c, blob(false))]));
    let up = STRIDE / 2;
    let p = o + IVec3::new(10, up as i32, 10) * VOXEL;
    edits.set(p, Sample::AIR);
    let samples = chunk_samples(&gen, &edits, c);
    assert_eq!(samples.iter().filter(|s| **s == sand).count(), VOLUME - 1);
    assert_eq!(chunk_of(p), c);
    let mut expect = vec![false; VOLUME];
    expect[10 + STRIDE * (up + STRIDE * 10)] = true;
    assert_eq!(edits.edited_in(c), expect, "this session's edits are marked");
}

/// Far, coarse nodes see a saved chunk's edits as they saw them before
/// it was saved: sample for sample the same buffers.
#[test]
fn coarse_nodes_see_saved_edits_as_made() {
    use crate::lod::{node_buffer, BoundsCache, NodeKey};
    let gen = WorldGen::default();
    let mut live = EditStore::default();
    // A pit and a pillar in chunk (1, 0, 1).
    let c = IVec3::new(1, 0, 1);
    let base = c * CHUNK_UNITS + ORIGIN;
    let (n, pillar) = (STRIDE as i32, STRIDE as i32 * 2 / 3);
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let p = IVec3::new(x, y, z);
                if (p - IVec3::new(20, 20, 20)).length_squared() < 100 {
                    live.set(base + p * VOXEL, Sample::AIR);
                }
                if (pillar..pillar + 4).contains(&x) && (pillar..pillar + 4).contains(&z) {
                    live.set(base + p * VOXEL, Sample::new(S_MAX, Material::Stone));
                }
            }
        }
    }
    let samples = chunk_samples(&gen, &live, c);
    let mask = live.edited_in(c);
    let saved = EditStore::with_saved(ChunkStore::new([(c, Blob { bytes: encode_edited(&samples, Some(&mask)), edited: true })]));
    for level in 0..4 {
        let key = NodeKey::holding(base, level);
        let lo = key.sample_origin();
        let hi = lo + CHUNK as i32 * key.step();
        let cache = BoundsCache::default();
        let a = node_buffer(key, &gen, &live.overlay(lo, hi), &cache).map(|b| b.samples().to_vec());
        let b = node_buffer(key, &gen, &saved.overlay(lo, hi), &cache).map(|b| b.samples().to_vec());
        assert!(a == b, "level {level}");
    }
}

#[test]
fn region_files_keep_other_chunks() {
    let dir = std::env::temp_dir().join(format!("atlas-regions-{}", std::process::id()));
    let regions = Regions { dir: dir.clone() };
    let blob = |bytes: Vec<u8>, edited| Arc::new(Blob { bytes, edited });
    let a = (IVec3::new(0, 0, 0), blob(vec![1, 2, 3], true));
    let b = (IVec3::new(1, -1, 0), blob(vec![4, 5], false));
    let far = (IVec3::new(40, 0, -3), blob(vec![6], false));
    regions.write(vec![a.clone(), far.clone()], true).unwrap();
    regions.write(vec![b.clone(), (a.0, blob(vec![9], false))], false).unwrap();
    let chunk = |chunk, bytes: Vec<u8>, version, edited| SavedChunk { chunk, bytes, version, edited };
    let mut all = regions.read_all().unwrap();
    all.sort_by_key(|s| (s.chunk.x, s.chunk.y, s.chunk.z));
    assert_eq!(all, vec![chunk(a.0, vec![9], 3, false), chunk(b.0, vec![4, 5], 3, false), chunk(far.0, vec![6], 3, false)]);
    regions.write(vec![(a.0, blob(vec![7], true))], true).unwrap();
    assert_eq!(regions.read_all().unwrap(), vec![chunk(a.0, vec![7], 3, true)]);
    assert_eq!(regions.holds_before_half(), Ok(false));

    // A version-1 file (no flags) still reads, unmarked.
    let mut v1 = Vec::new();
    v1.extend_from_slice(MAGIC);
    v1.extend_from_slice(&1u32.to_le_bytes());
    v1.extend_from_slice(&1u32.to_le_bytes());
    for v in [40i32, 0, 5] {
        v1.extend_from_slice(&v.to_le_bytes());
    }
    v1.extend_from_slice(&36u64.to_le_bytes());
    v1.extend_from_slice(&2u32.to_le_bytes());
    v1.extend_from_slice(&[8, 9]);
    std::fs::write(regions.file(IVec2::new(1, 0)), v1).unwrap();
    let mut all = regions.read_all().unwrap();
    all.sort_by_key(|s| (s.chunk.x, s.chunk.y, s.chunk.z));
    assert_eq!(all, vec![chunk(a.0, vec![7], 3, true), chunk(IVec3::new(40, 0, 5), vec![8, 9], 1, false)]);

    // Nothing is written into a world holding an old file, whichever file it is meant for.
    assert_eq!(regions.holds_before_half(), Ok(true));
    let files = || [IVec2::ZERO, IVec2::new(1, 0)].map(|r| std::fs::read(regions.file(r)).unwrap());
    let before = files();
    for c in [a.0, IVec3::new(40, 0, 5), IVec3::new(-100, 0, 0)] {
        assert!(regions.write(vec![(c, blob(vec![1], true))], false).unwrap_err().contains("old resolution"));
    }
    assert_eq!(files(), before);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A whole-world save that fails half-way leaves the old one whole.
#[test]
fn a_failed_save_keeps_the_old_world() {
    let dir = std::env::temp_dir().join(format!("atlas-regions-failed-{}", std::process::id()));
    let regions = Regions { dir: dir.clone() };
    let blob = |n: u8| Arc::new(Blob { bytes: vec![n], edited: true });
    let (near, far) = (IVec3::ZERO, IVec3::new(40, 0, 0));
    regions.write(vec![(near, blob(1)), (far, blob(2))], true).unwrap();
    // Something in the way of writing the new world.
    std::fs::write(regions.beside_dir("new"), "in the way").unwrap();
    assert!(regions.write(vec![(near, blob(3))], true).is_err());
    let mut all = regions.read_all().unwrap();
    all.sort_by_key(|s| s.chunk.x);
    let held: Vec<_> = all.iter().map(|s| (s.chunk, s.bytes.clone(), s.edited)).collect();
    assert_eq!(held, vec![(near, vec![1], true), (far, vec![2], true)]);
    std::fs::remove_file(regions.beside_dir("new")).unwrap();
    // Cut off with the old world aside and the new one not in yet.
    std::fs::rename(&dir, regions.beside_dir("old")).unwrap();
    assert_eq!(regions.read_all().unwrap().len(), 2);
    // Done, it leaves only the new one.
    regions.write(vec![(near, blob(3))], true).unwrap();
    assert_eq!(regions.read_all().unwrap(), vec![SavedChunk { chunk: near, bytes: vec![3], version: 3, edited: true }]);
    assert!(!regions.beside_dir("old").exists() && !regions.beside_dir("new").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Garbage is an error, not a panic or an allocation of its size.
#[test]
fn a_broken_region_file_is_an_error() {
    let path = std::env::temp_dir().join(format!("atlas-region-broken-{}.bvr", std::process::id()));
    let head = |count: u32| [&MAGIC[..], &VERSION.to_le_bytes(), &count.to_le_bytes()].concat();
    let mut wild = head(1);
    wild.extend([0; 12]);
    wild.extend(u64::MAX.to_le_bytes());
    wild.extend(9u32.to_le_bytes());
    wild.extend(1u32.to_le_bytes());
    for bytes in [Vec::new(), b"not one".to_vec(), MAGIC.to_vec(), head(u32::MAX), head(1), wild] {
        std::fs::write(&path, &bytes).unwrap();
        assert!(read_region(&path).is_err(), "{} bytes", bytes.len());
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn chunks_compressed_ahead_go_stale_when_edited() {
    let mut edits = EditStore::default();
    let mut saves = ChunkSaves::new(1);
    let blob = |n: u8| Arc::new(Blob { bytes: vec![n], edited: false });
    let (a, b) = (IVec3::ZERO, IVec3::X);
    let p = |c: IVec3| c * CHUNK_UNITS + ORIGIN + 5 * VOXEL;
    edits.set(p(a), Sample(1));
    saves.keep_ready(saves.world, edits.stamp(), vec![(a, blob(1)), (b, blob(2))]);
    assert!(saves.ready(a, &edits).is_some(), "the edit came before");
    edits.set(p(b), Sample(1));
    assert!(saves.ready(b, &edits).is_none(), "edited after: stale");
    assert_eq!(saves.ready(a, &edits).unwrap().bytes, vec![1]);
    saves.written(&[a]);
    assert!(saves.ready(a, &edits).is_none());
    // A load: what was compressed before (or is still being) is dropped.
    let world = saves.world;
    saves.keep_ready(world, edits.stamp(), vec![(a, blob(3))]);
    saves.new_world();
    assert!(saves.ready(a, &EditStore::default()).is_none());
    saves.keep_ready(world, 0, vec![(b, blob(4))]);
    assert!(saves.ready(b, &EditStore::default()).is_none());
}

#[test]
fn slots_write_what_changed() {
    let mut saves = ChunkSaves::new(2);
    saves.visited.extend([IVec3::ZERO, IVec3::X]);
    let (all, wipe) = saves.to_write(0, []);
    assert!(wipe && all.len() == 2);
    saves.synced[0] = Some(all.into_iter().collect());
    assert_eq!(saves.to_write(0, []).0.len(), 0);
    saves.edited([IVec3::X]);
    saves.visited.insert(IVec3::Z);
    let (mut next, wipe) = saves.to_write(0, []);
    next.sort_by_key(|c| (c.x, c.z));
    assert!(!wipe);
    assert_eq!(next, vec![IVec3::Z, IVec3::X]);
}
