use super::*;
use crate::terrain::stream::Resident;
use atlas_mesh::transition::ALL_FACES;
use atlas_world::{generator::{WorldGen, WINDOW_CHUNKS}, lod::Window};

fn lod() -> TerrainLod {
    TerrainLod::new(WorldGen::default(), Window::at_origin(WINDOW_CHUNKS), Handle::default())
}

fn put(lod: &mut TerrainLod, key: NodeKey, shown: bool, rock: bool) {
    lod.resident.insert(key, Resident { entity: None, shown, faces: ALL_FACES });
    lod.keep_faces(key, if rock { Faces::Rock } else { Faces::Open });
}

#[test]
fn a_face_is_open_only_beside_a_chunk_of_its_level() {
    let mut lod = lod();
    let key = NodeKey { level: 1, index: IVec3::new(4, 0, 6) };
    put(&mut lod, key, true, false);
    // Nothing there, whatever the reason: closed.
    assert!((0..6).all(|face| lod.needs_cap(key, face)));
    for face in 0..6 {
        // A level coarser, two coarser, finer: closed; but for rock right across it.
        let coarse = coarser_across(key, face);
        // Inside its parent only the parent is a level coarser there: no neighbour.
        if coarse.contains(key) {
            continue;
        }
        for (rock, need) in [(false, true), (true, false)] {
            put(&mut lod, coarse, true, rock);
            assert_eq!(lod.needs_cap(key, face), need, "face {face}, a coarser one of rock: {rock}");
            assert!(lod.needs_cap(coarse, face ^ 1), "face {face}: the coarser one stays open");
        }
        lod.resident.remove(&coarse);
    }
    for face in 0..6 {
        let finer = finer_across(key, face);
        finer.iter().for_each(|k| put(&mut lod, *k, true, true));
        assert!(!lod.needs_cap(key, face), "face {face}, all rock across it");
        put(&mut lod, finer[2], true, false);
        assert!(lod.needs_cap(key, face), "face {face}, one of four not rock");
        finer.iter().for_each(|k| _ = lod.resident.remove(k));
        // Its own level: open, once that is shown.
        put(&mut lod, across(key, face), false, false);
        assert!(lod.needs_cap(key, face), "face {face}, its neighbour not shown yet");
        put(&mut lod, across(key, face), true, false);
        assert!(!lod.needs_cap(key, face), "face {face}, beside one of its level");
        for stale in [key, across(key, face)] {
            lod.stale.insert(stale);
            assert!(lod.needs_cap(key, face), "face {face}: {stale:?} is of other samples");
            lod.stale.remove(&stale);
        }
        lod.resident.remove(&across(key, face));
    }
    put(&mut lod, key, false, false);
    assert!((0..6).all(|face| !lod.needs_cap(key, face)), "not shown itself");
}

/// Whatever a chunk does, those whose caps change for it are looked at.
#[test]
fn a_change_touches_every_chunk_whose_caps_it_changes() {
    let mut lod = lod();
    // Three levels round a corner of the lattice, below zero too.
    let keys: Vec<NodeKey> = (0..3u8).flat_map(|level| {
        let r = 4 >> level;
        (-r..r).flat_map(move |z| (-r..r).flat_map(move |y| (-r..r).map(move |x| NodeKey { level, index: IVec3::new(x, y, z) })))
    }).collect();
    let needs = |lod: &TerrainLod| keys.iter().map(|k| (0..6).fold(0u8, |m, face| m | (lod.needs_cap(*k, face) as u8) << face)).collect::<Vec<_>>();
    let mut random = 5u32;
    let mut next = |n: usize| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) as usize % n
    };
    let mut before = needs(&lod);
    let mut changed = 0;
    for _ in 0..1500 {
        lod.caps.dirty.clear();
        let key = keys[next(keys.len())];
        let what = next(4);
        if what == 0 && lod.resident.contains_key(&key) {
            lod.make_stale(vec![key]);
        } else if what == 1 {
            lod.stale.remove(&key);
            lod.resident.remove(&key);
            lod.forget_faces(key);
        } else {
            lod.stale.remove(&key);
            put(&mut lod, key, next(4) != 0, next(2) == 0);
        }
        let after = needs(&lod);
        for (i, k) in keys.iter().enumerate().filter(|(i, _)| before[*i] != after[*i]) {
            assert!(lod.caps.dirty.contains(k), "{key:?} changed the caps of {k:?} from {:06b} to {:06b}, unseen", before[i], after[i]);
            changed += 1;
        }
        before = after;
    }
    assert!(changed > 1500, "only {changed} changes");
}

/// Chunks come, are dug, split and go: after each step there is a cap or wall wherever one is
/// needed and there is rock, and nowhere else; and in the end no mesh is left over.
#[test]
#[allow(clippy::type_complexity)]
fn caps_and_walls_are_there_where_needed_and_go() {
    use atlas_world::{edits::Overlay, foliage::Felled, lod::BoundsCache};
    use bevy::ecs::system::SystemState;
    use crate::terrain::stream::{build_mesh, Built, Source};
    type Streaming<'w, 's> = SystemState<(Commands<'w, 's>, ResMut<'w, TerrainLod>, ResMut<'w, Assets<Mesh>>, Query<'w, 's, &'static Mesh3d>, ResMut<'w, Culling>, Res<'w, Time>)>;
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Culling>();
    world.init_resource::<Time>();
    world.insert_resource(lod());
    let gen = WorldGen::default();
    let build = |key: NodeKey| build_mesh(key, &gen, Source { window: None, edits: Overlay::default(), sunward: Overlay::default(), torches: Vec::new(), disk: None }, &BoundsCache::default(), ALL_FACES, &Felled::default(), None, 1);
    // What a frame's streaming does, with `change` for its middle.
    let step = |world: &mut World, what: &str, change: &mut dyn FnMut(&mut TerrainLod, &mut Commands, &mut Assets<Mesh>, &Query<&Mesh3d>, &mut Culling, &Time)| {
        let mut state: Streaming = SystemState::new(world);
        let (mut commands, mut lod, mut meshes, handles, mut culling, time) = state.get_mut(world).unwrap();
        change(&mut lod, &mut commands, &mut meshes, &handles, &mut culling, &time);
        lod.update_caps(&mut commands, &mut meshes, &handles, &culling);
        state.apply(world);
        let lod = world.resource::<TerrainLod>();
        for &key in lod.resident.keys() {
            for face in 0..6 {
                let need = lod.needs_cap(key, face);
                let has = lod.parts.get(&key).is_some_and(|p| p.iter().filter(|p| p.seam == Some(face)).count() == 1);
                let rock = lod.caps.outlines.get(&key).is_some_and(|o| o[face].is_some());
                assert_eq!(has, need && rock, "{what}: the cap of {key:?} on face {face}");
                assert_eq!(lod.caps.walls.contains_key(&(key, face)), need && lod.caps.rock.contains(&key), "{what}: the wall of {key:?} on face {face}");
            }
        }
        assert!(lod.caps.walls.keys().all(|(k, _)| lod.resident.contains_key(k)), "{what}: a wall of a chunk that is gone");
        (lod.parts.values().flatten().filter(|p| p.seam.is_some()).count(), lod.caps.walls.len())
    };
    let show = |lod: &mut TerrainLod, key: NodeKey| {
        lod.resident.get_mut(&key).unwrap().shown = true;
        lod.touch_caps(key);
    };
    let (a, b, under) = (NodeKey { level: 1, index: IVec3::new(-7, 0, -2) }, NodeKey { level: 1, index: IVec3::new(-6, 0, -2) }, NodeKey { level: 1, index: IVec3::new(-7, -1, -2) });
    let alone = step(&mut world, "one", &mut |lod, c, m, h, cull, _| {
        lod.install(c, m, h, cull, a, build(a));
        show(lod, a);
    });
    assert!(alone.0 >= 4 && alone.1 == 0, "{alone:?}");
    let two = step(&mut world, "two and rock", &mut |lod, c, m, h, cull, _| {
        for (key, built) in [(b, build(b)), (under, Built::uniform(true))] {
            lod.install(c, m, h, cull, key, built);
            show(lod, key);
        }
    });
    assert!(two.0 > alone.0 && two.1 >= 4, "{two:?}");
    let stale = step(&mut world, "one of two dug", &mut |lod, _, _, _, _, _| lod.make_stale(vec![b]));
    assert!(stale.0 > two.0, "{stale:?}: the two don't fit now");
    let again = step(&mut world, "built again", &mut |lod, c, m, h, cull, _| lod.install(c, m, h, cull, b, build(b)));
    assert_eq!(again, two);
    step(&mut world, "rock dug into", &mut |lod, c, m, h, cull, _| lod.install(c, m, h, cull, under, Built::uniform(false)));
    step(&mut world, "out of sight", &mut |lod, c, m, h, cull, _| lod.install(c, m, h, cull, a, Built::stand_in()));
    let none = step(&mut world, "gone", &mut |lod, c, m, h, cull, t| [a, b, under].into_iter().for_each(|k| lod.retire(c, m, h, cull, t, k)));
    assert_eq!(none, (0, 0));
    // All that was drawn is doomed, each once.
    let lod = world.resource::<TerrainLod>();
    let mut doomed: Vec<_> = lod.doomed.iter().flat_map(|d| d.1.clone()).collect();
    let (count, left) = (doomed.len(), world.resource::<Assets<Mesh>>().len());
    doomed.sort();
    doomed.dedup();
    assert_eq!((doomed.len(), count), (left - lod.fading.len(), count), "meshes left that nothing takes away");
    assert_eq!(doomed.len(), count, "a mesh doomed twice");
}

/// Dug across a face while the chunk there is built anew in the background: that one has the
/// new samples, this one waits for its remesh. Closed until it is done, and only then.
#[test]
fn a_chunk_built_beside_one_waiting_for_its_remesh_is_closed_off() {
    let mut lod = lod();
    let dug = NodeKey { level: 0, index: IVec3::new(3, 0, 5) };
    put(&mut lod, dug, true, false);
    for face in 0..6 {
        let (new, far) = (across(dug, face), across(across(dug, face), face));
        [new, far].into_iter().for_each(|k| put(&mut lod, k, true, false));
        // Dug, but nothing built: both of the old samples.
        lod.note_remeshes([dug]);
        assert!(!lod.needs_cap(dug, face), "face {face}: nothing was built yet");
        put(&mut lod, new, true, false);
        lod.came_from_behind(new);
        assert!(lod.needs_cap(dug, face) && lod.needs_cap(new, face ^ 1), "face {face}: open between old and new");
        assert!(lod.caps.dirty.contains(&dug) && lod.caps.dirty.contains(&new));
        // Another, away from what is dug, needs nothing.
        lod.came_from_behind(far);
        assert!(!lod.caps.ahead.contains(&far));
        lod.caps.dirty.clear();
        lod.note_remeshes([]);
        assert!(!lod.needs_cap(dug, face) && !lod.needs_cap(new, face ^ 1), "face {face}: both are new now");
        assert!(lod.caps.dirty.contains(&dug) && lod.caps.dirty.contains(&new), "face {face}: and nobody looks");
        [new, far].iter().for_each(|k| _ = lod.resident.remove(k));
    }
}

/// After a load the old world stands closed as it is, without a cap for every chunk at once;
/// what is new is closed off from it.
#[test]
fn a_load_caps_only_where_old_and_new_meet() {
    let mut lod = lod();
    let (a, b) = (NodeKey { level: 1, index: IVec3::new(4, 0, 6) }, NodeKey { level: 1, index: IVec3::new(5, 0, 6) });
    let odd = NodeKey { level: 1, index: IVec3::new(3, 0, 6) };
    [a, b, odd].into_iter().for_each(|k| put(&mut lod, k, true, false));
    // Dug before the load, and never built again.
    lod.make_stale(vec![odd]);
    lod.rebuild_all();
    assert!(!lod.needs_cap(a, 1) && !lod.needs_cap(b, 0), "both of the old world");
    assert!(lod.needs_cap(a, 0) && lod.needs_cap(odd, 1), "one was stale before");
    lod.stale.remove(&b);
    put(&mut lod, b, true, false);
    assert!(lod.needs_cap(a, 1) && lod.needs_cap(b, 0), "old beside new");
    lod.stale.remove(&a);
    put(&mut lod, a, true, false);
    assert!(!lod.needs_cap(a, 1) && !lod.needs_cap(b, 0), "both new");
}

/// Two loads close together: what is left of the first world fits nothing of the second.
#[test]
fn chunks_of_two_loads_ago_fit_nothing_newer() {
    let mut lod = lod();
    let (a, b) = (NodeKey { level: 1, index: IVec3::new(4, 0, 6) }, NodeKey { level: 1, index: IVec3::new(5, 0, 6) });
    [a, b].into_iter().for_each(|k| put(&mut lod, k, true, false));
    lod.begin_load();
    lod.rebuild_all();
    // Only one is built before the next.
    lod.stale.remove(&b);
    put(&mut lod, b, true, false);
    lod.begin_load();
    lod.rebuild_all();
    assert!(lod.needs_cap(a, 1) && lod.needs_cap(b, 0));
}

/// What is built while a load's window is still being made may be of either world.
#[test]
fn a_chunk_built_during_a_load_fits_nothing_until_it_is_built_again() {
    let mut lod = lod();
    let [a, b, c] = [4, 5, 6].map(|x| NodeKey { level: 1, index: IVec3::new(x, 0, 6) });
    [a, b, c].into_iter().for_each(|k| put(&mut lod, k, true, false));
    lod.begin_load();
    [b, c].into_iter().for_each(|k| put(&mut lod, k, true, false));
    assert!(lod.needs_cap(a, 1) && lod.needs_cap(b, 0) && lod.needs_cap(b, 1));
    // F9 once more, before the window came.
    lod.begin_load();
    lod.rebuild_all();
    assert!(lod.needs_cap(a, 1) && lod.needs_cap(b, 0) && lod.needs_cap(b, 1));
    for k in [a, b, c] {
        lod.stale.remove(&k);
        put(&mut lod, k, true, false);
    }
    assert!(!lod.needs_cap(a, 1) && !lod.needs_cap(b, 0) && !lod.needs_cap(b, 1));
}

/// A stand-in come into sight is marked for a build every frame until then: that changes no cap
/// beside it, but for one of rock, whose walls are looked at again.
#[test]
fn marking_a_stand_in_leaves_caps_true() {
    for rock in [false, true] {
        let mut lod = lod();
        let (a, b) = (NodeKey { level: 1, index: IVec3::new(4, 0, 6) }, NodeKey { level: 1, index: IVec3::new(5, 0, 6) });
        put(&mut lod, a, true, false);
        put(&mut lod, b, true, rock);
        lod.beyond.insert(b);
        for unbuilt in [HashSet::default(), HashSet::from_iter([b])] {
            lod.caps.dirty.clear();
            let before = [lod.needs_cap(a, 1), lod.needs_cap(b, 0)];
            let risen = if unbuilt.is_empty() { vec![b] } else { Vec::new() };
            lod.mark_rising(risen, &unbuilt);
            assert_eq!(lod.stale.contains(&b), unbuilt.is_empty());
            let changed = before != [lod.needs_cap(a, 1), lod.needs_cap(b, 0)];
            assert!(!changed || lod.caps.dirty.contains(&a) && lod.caps.dirty.contains(&b), "rock {rock}: changed and not touched");
            assert_eq!(lod.caps.dirty.is_empty(), !rock);
        }
    }
}

/// A chunk all of rock beside a dug one of another level has a wall where that has air, out of
/// sight too, as the culling will have it after a moment; and none where there is no air.
#[test]
fn a_wall_stays_while_a_dug_chunk_of_another_level_sees_it() {
    use atlas_mesh::{sky::Sky, sun::Sun, Masks};
    use atlas_voxel::{Sample, VoxelBuffer};
    let mut lod = lod();
    for fine in [NodeKey { level: 1, index: IVec3::new(7, 0, 12) }, NodeKey { level: 1, index: IVec3::new(-6, -1, 3) }] {
        for face in 0..6 {
            let coarse = coarser_across(fine, face);
            if coarse.contains(fine) {
                continue;
            }
            // Air over the face, but for the outermost cells.
            let dug = |on: usize| VoxelBuffer::from_fn(CHUNK, |x, y, z| {
                let p = [x, y, z];
                let depth = if on.is_multiple_of(2) { p[on / 2] } else { CHUNK - 1 - p[on / 2] };
                let inside = (0..3).all(|a| a == on / 2 || (10..50).contains(&p[a]));
                if depth < 8 && inside { Sample::AIR } else { Sample::new(255, Material::Stone) }
            });
            let outlines = |b: &VoxelBuffer| {
                let masks = Masks::of_buffer(b);
                let (sky, land) = (Sky::of(&masks, false), |_| 1.0);
                let sun = Sun::of(&masks, &land);
                Faces::Outlines(Box::new(std::array::from_fn(|f| Outline::of(b, &masks, &sky, &sun, f))))
            };
            for (rock, other) in [(coarse, fine), (fine, coarse)] {
                let toward = if rock == coarse { face ^ 1 } else { face };
                for (on, need) in [(toward ^ 1, true), (toward, false)] {
                    put(&mut lod, rock, true, true);
                    put(&mut lod, other, true, false);
                    lod.keep_faces(other, outlines(&dug(on)));
                    assert_eq!(lod.needs_cap(rock, toward), need, "{rock:?} face {toward}, air on face {on} of {other:?}");
                    // No line asks for it: it goes out of sight.
                    lod.keep_faces(rock, Faces::Unknown);
                    lod.beyond.insert(rock);
                    assert_eq!(lod.needs_cap(rock, toward), need, "out of sight: {rock:?} face {toward}");
                    lod.beyond.remove(&rock);
                    [rock, other].iter().for_each(|k| {
                        lod.resident.remove(k);
                        lod.forget_faces(*k);
                    });
                }
            }
        }
    }
}
