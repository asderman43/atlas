//! Which chunks show their rock closed off on which faces (`atlas_mesh::caps`), so that no seam is
//! open where detail changes.
//!
//! **The rule:** a chunk's face needs no cap where the chunk of its own level across it is shown:
//! the two end on the same samples, unless one is stale (built before an edit the other knows).
//! Everywhere else it has one, whatever is there. (A chunk out of sight counts as shown, though
//! nothing of it is built: what is seen there is a gap until it is, cap or not.) A chunk with
//! its caps is closed by itself, so nothing waits for a neighbour, and none has to be a level
//! apart at most.
//!
//! A build keeps an outline of each face; the cap is made here when it is to be shown, in some
//! 20 us. One no longer needed stays [`OVERLAP_FRAMES`], since what makes it needless is drawn
//! only from the next frame.
//!
//! A chunk that is all rock has no mesh, and still closes off its neighbours of other levels: it
//! gets walls, entities of their own.

use bevy::{
    pbr::NotShadowCaster,
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::{primitives::Aabb, view::RenderLayers},
};

use atlas_mesh::{caps::{wall, Outline}, Packed};
use atlas_voxel::Material;
use atlas_world::{lod::{NodeKey, LEVELS}, terrain::CHUNK};

use super::{across, bytes_of, coarser_across, finer_across, node_transform, Part, TerrainLod, OVERLAP_FRAMES, SHADOW_LEVELS};
use crate::{render::terrain::material::terrain_mesh, visibility::{Culling, CULLED_LAYER}};

/// What is kept to close chunks off.
#[derive(Default)]
pub(super) struct Caps {
    /// Per chunk with a mesh, its faces' outlines.
    outlines: HashMap<NodeKey, [Option<Outline>; 6]>,
    /// The chunks that are all rock, and their walls there now.
    rock: HashSet<NodeKey>,
    walls: HashMap<(NodeKey, usize), Entity>,
    /// Chunks whose caps may have to change: one across a face came, went, showed, hid or
    /// changed.
    dirty: HashSet<NodeKey>,
}

/// What a build says of its faces.
pub(super) enum Faces {
    /// Not known, or all air: nothing to close off.
    Open,
    Rock,
    Outlines(Box<[Option<Outline>; 6]>),
}

impl TerrainLod {
    /// A chunk was built.
    pub(super) fn keep_faces(&mut self, key: NodeKey, faces: Faces) {
        self.forget_faces(key);
        match faces {
            Faces::Open => {}
            Faces::Rock => _ = self.caps.rock.insert(key),
            Faces::Outlines(o) => _ = self.caps.outlines.insert(key, *o),
        }
    }

    /// A chunk goes, or is another now.
    pub(super) fn forget_faces(&mut self, key: NodeKey) {
        self.caps.outlines.remove(&key);
        self.caps.rock.remove(&key);
        self.touch_caps(key);
    }

    /// The chunk's caps, and those of the chunks across its faces, may have to change.
    pub(super) fn touch_caps(&mut self, key: NodeKey) {
        let dirty = &mut self.caps.dirty;
        dirty.insert(key);
        for face in 0..6 {
            dirty.insert(across(key, face));
            if key.level + 1 < LEVELS {
                dirty.insert(coarser_across(key, face));
            }
            if key.level > 0 {
                dirty.extend(finer_across(key, face));
            }
        }
    }

    /// Whether a chunk is to be closed off on a face: shown, and not beside one of its level. (Nor
    /// where all across it is rock: nothing sees the cap.)
    fn needs_cap(&self, key: NodeKey, face: usize) -> bool {
        let fits = |k: NodeKey| self.is_shown(k) && !self.stale.contains(&k) && !self.stale.contains(&key);
        // (Across a face inside its parent there is no coarser one, but the parent itself.)
        let rock = |k: NodeKey| self.is_shown(k) && self.caps.rock.contains(&k) && !k.contains(key);
        self.is_shown(key)
            && !fits(across(key, face))
            && !(key.level + 1 < LEVELS && rock(coarser_across(key, face)))
            && !(key.level > 0 && finer_across(key, face).into_iter().all(rock))
    }

    /// Shows the caps now needed, and lets the needless go. (At the end of a frame's streaming.)
    pub(super) fn update_caps(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &Culling) {
        let mut dirty = std::mem::take(&mut self.caps.dirty);
        for key in dirty.drain() {
            for face in 0..6 {
                let need = self.needs_cap(key, face);
                self.update_wall(commands, meshes, handles, key, face, need);
                self.update_cap(commands, meshes, handles, culling, key, face, need);
            }
        }
        // Its room is used again.
        self.caps.dirty = dirty;
    }

    #[allow(clippy::too_many_arguments)]
    fn update_cap(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &Culling, key: NodeKey, face: usize, need: bool) {
        let Some(parts) = self.parts.get_mut(&key) else { return };
        match parts.iter().position(|p| p.seam == Some(face)) {
            None if need => {
                let Some(chunk) = self.resident.get(&key).and_then(|r| r.entity) else { return };
                let Some(outline) = self.caps.outlines.get(&key).and_then(|o| o[face].as_ref()) else { return };
                let cap = outline.cap();
                let triangles = cap.triangle_count();
                let (mesh, aabb) = as_mesh(cap);
                let bytes = bytes_of(&mesh);
                let mut child = commands.spawn((Name::new("Cap"), Mesh3d(meshes.add(mesh)), aabb, MeshMaterial3d(self.material.clone()), Transform::IDENTITY, Visibility::Inherited, ChildOf(chunk)));
                if key.level >= SHADOW_LEVELS {
                    child.insert(NotShadowCaster);
                }
                if culling.hides(key) {
                    child.insert(RenderLayers::layer(CULLED_LAYER));
                }
                parts.push(Part { entity: child.id(), triangles, bytes, tree: false, seam: Some(face) });
            }
            Some(i) if !need => {
                let part = parts.remove(i);
                self.doomed.push((part.entity, mesh_of(handles, part.entity), OVERLAP_FRAMES));
            }
            _ => {}
        }
    }

    fn update_wall(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, key: NodeKey, face: usize, need: bool) {
        let need = need && self.caps.rock.contains(&key);
        match self.caps.walls.get(&(key, face)) {
            None if need => {
                // Of the rock in the middle of the face.
                let mut at = (key.min() + key.max()) / 2;
                at[face / 2] = if face.is_multiple_of(2) { key.min() } else { key.max() }[face / 2];
                let columns = self.gen.columns(at.xz(), key.step(), [1, 1]);
                let sample = self.gen.fill(&columns, at.y, 1)[0];
                // It may be rock by an edit alone.
                let material = if sample.is_solid() { sample.material() } else { Material::Stone };
                let (mesh, aabb) = as_mesh(wall(CHUNK, face, material));
                let wall = commands.spawn((Name::new("Wall"), Mesh3d(meshes.add(mesh)), aabb, MeshMaterial3d(self.material.clone()), node_transform(key), NotShadowCaster));
                self.caps.walls.insert((key, face), wall.id());
            }
            Some(&wall) if !need => {
                self.caps.walls.remove(&(key, face));
                self.doomed.push((wall, mesh_of(handles, wall), OVERLAP_FRAMES));
            }
            _ => {}
        }
    }
}

fn as_mesh(cap: Packed) -> (Mesh, Aabb) {
    let (lo, hi) = cap.bounds;
    (terrain_mesh(cap), Aabb::from_min_max(lo, hi))
}

fn mesh_of(handles: &Query<&Mesh3d>, e: Entity) -> Vec<AssetId<Mesh>> {
    handles.get(e).map(|h| h.id()).into_iter().collect()
}

#[cfg(test)]
mod tests {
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
        let build = |key: NodeKey| build_mesh(key, &gen, Source { window: None, edits: Overlay::default() }, &BoundsCache::default(), ALL_FACES, &Felled::default(), None, 1);
        // What a frame's streaming does, with `change` for its middle.
        let step = |world: &mut World, what: &str, change: &mut dyn FnMut(&mut TerrainLod, &mut Commands, &mut Assets<Mesh>, &Query<&Mesh3d>, &mut Culling, &Time)| {
            let mut state: Streaming = SystemState::new(world);
            let (mut commands, mut lod, mut meshes, handles, mut culling, time) = state.get_mut(world);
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
}
