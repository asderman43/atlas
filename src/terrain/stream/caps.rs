//! Which chunks show their rock closed off on which faces (`atlas_mesh::caps`), so that no seam is
//! open where detail changes.
//!
//! **The rule:** a chunk's face needs no cap where the chunk of its own level across it is shown:
//! the two end on the same samples, unless one is of other samples: stale (built before an edit
//! the other knows), or ahead (built after an edit the other still waits to be remeshed for).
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
//! gets walls, entities of their own, only where the chunk across has air there: by the generator
//! alone that never is, but digging does it. It keeps them out of sight, since the culling's lines
//! end on what lies before it and don't ask for it.

use bevy::{
    camera::{primitives::Aabb, visibility::{NoAutoAabb, RenderLayers}},
    light::NotShadowCaster,
    platform::collections::{HashMap, HashSet},
    prelude::*,
};

use atlas_mesh::{caps::{wall, Outline}, Packed};
use atlas_voxel::Material;
use atlas_world::{lod::{NodeKey, LEVELS}, terrain::{CHUNK, STRIDE}};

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
    /// Level-0 chunks dug and not remeshed yet.
    waiting: HashSet<NodeKey>,
    /// Those built in the background beside one that was waiting: maybe of newer samples than it.
    /// Until nothing waits.
    ahead: HashSet<NodeKey>,
    /// Those still of the world before a load, by the samples that had then: they fit each other
    /// and nothing else.
    before_load: HashSet<NodeKey>,
    /// A load has begun (the edits are the new world's) and the window isn't in yet. What is built
    /// meanwhile may be of either world, or both: until it is built again it fits nothing.
    loading: bool,
    unsure: HashSet<NodeKey>,
}

/// What a build says of its faces.
pub(super) enum Faces {
    /// Nothing was built. (What was known to be all rock still is, for all that is drawn.)
    Unknown,
    /// All air: nothing to close off.
    Open,
    Rock,
    Outlines(Box<[Option<Outline>; 6]>),
}

impl TerrainLod {
    /// A chunk was built.
    pub(super) fn keep_faces(&mut self, key: NodeKey, faces: Faces) {
        let rock = self.caps.rock.contains(&key);
        self.forget_faces(key);
        if self.caps.loading {
            self.caps.unsure.insert(key);
        }
        match faces {
            Faces::Unknown if rock => _ = self.caps.rock.insert(key),
            Faces::Unknown | Faces::Open => {}
            Faces::Rock => _ = self.caps.rock.insert(key),
            Faces::Outlines(o) => _ = self.caps.outlines.insert(key, *o),
        }
    }

    /// A chunk goes, or is another now.
    pub(super) fn forget_faces(&mut self, key: NodeKey) {
        self.caps.outlines.remove(&key);
        self.caps.rock.remove(&key);
        self.caps.ahead.remove(&key);
        self.caps.before_load.remove(&key);
        self.caps.unsure.remove(&key);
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

    /// The edits are another world's from now on; [`TerrainLod::rebuild_all`] comes once the
    /// window is that world's too.
    pub fn begin_load(&mut self) {
        // One more load before the last one's window came: those of the first world still are.
        if self.caps.loading {
            return;
        }
        self.caps.loading = true;
        self.relight.begin_load();
        // Not those stale by now: they are of a world before, or didn't fit their neighbours either.
        self.caps.before_load = self.resident.keys().filter(|k| !self.stale.contains(*k)).copied().collect();
    }

    /// These are of another world than what is built from now on.
    pub(super) fn load_over(&mut self, keys: Vec<NodeKey>) {
        self.begin_load();
        self.caps.loading = false;
        self.make_stale(keys);
    }

    /// Whether a stand-in is to be built changed: that counts only for one all of rock, which has
    /// walls ([`TerrainLod::fit`]).
    pub(super) fn stand_in_marked(&mut self, key: NodeKey) {
        if self.caps.rock.contains(&key) {
            self.touch_caps(key);
        }
    }

    /// The level-0 chunks dug and not remeshed yet.
    pub(super) fn wait_for_remeshes(&mut self, waiting: HashSet<NodeKey>) {
        self.caps.waiting = waiting;
        if self.caps.waiting.is_empty() {
            for key in std::mem::take(&mut self.caps.ahead) {
                self.touch_caps(key);
            }
        }
    }

    /// A chunk built in the background is in place.
    pub(super) fn came_from_behind(&mut self, key: NodeKey) {
        if (0..6).any(|face| self.caps.waiting.contains(&across(key, face))) {
            self.caps.ahead.insert(key);
            self.touch_caps(key);
        }
    }

    /// Whether two chunks of one level side by side end on the same samples.
    fn fit(&self, a: NodeKey, b: NodeKey) -> bool {
        let Caps { ahead, before_load, unsure, rock, .. } = &self.caps;
        // Nothing of it is there to end on samples: what is seen there is a gap, cap or not.
        if [a, b].iter().any(|k| self.is_beyond(*k) && !rock.contains(k)) {
            return true;
        }
        let neither = |set: &HashSet<NodeKey>| !set.contains(&a) && !set.contains(&b);
        let worlds = [a, b].map(|k| before_load.contains(&k));
        neither(ahead) && neither(unsure) && worlds[0] == worlds[1] && (worlds[0] || neither(&self.stale))
    }

    /// Whether a chunk across a face of one that is all rock has air there: only then is a wall
    /// seen. Where nothing is shown, it may be.
    fn sees_rock(&self, key: NodeKey, face: usize) -> bool {
        let air = |k: NodeKey, from: [usize; 3], cells: usize| match self.caps.outlines.get(&k) {
            Some(o) => !o[face ^ 1].as_ref().is_some_and(|o| o.rock_over(from, cells)),
            None => !self.caps.rock.contains(&k) && !self.is_beyond(k),
        };
        let beside = across(key, face);
        if self.is_shown(beside) {
            return air(beside, [0; 3], STRIDE);
        }
        let coarse = coarser_across(key, face);
        if key.level + 1 < LEVELS && self.is_shown(coarse) && !coarse.contains(key) {
            // It has this chunk's face on a quarter of its own.
            let from = (key.index & 1).to_array().map(|i| i as usize * STRIDE / 2);
            return air(coarse, from, STRIDE / 2);
        }
        let finer = if key.level > 0 { finer_across(key, face).to_vec() } else { Vec::new() };
        !finer.iter().any(|k| self.is_shown(*k)) || finer.into_iter().any(|k| self.is_shown(k) && air(k, [0; 3], STRIDE))
    }

    /// Whether a chunk is to be closed off on a face: shown, and not beside one of its level. (Nor
    /// where all across it is rock: nothing sees the cap.)
    fn needs_cap(&self, key: NodeKey, face: usize) -> bool {
        // (Across a face inside its parent there is no coarser one, but the parent itself.)
        let rock = |k: NodeKey| self.is_shown(k) && self.caps.rock.contains(&k) && !k.contains(key);
        self.is_shown(key)
            && !(self.is_shown(across(key, face)) && self.fit(key, across(key, face)))
            && !(key.level + 1 < LEVELS && rock(coarser_across(key, face)))
            && !(key.level > 0 && finer_across(key, face).into_iter().all(rock))
            && (!self.caps.rock.contains(&key) || self.sees_rock(key, face))
    }

    /// Shows the caps now needed, and lets the needless go. (At the end of a frame's streaming.)
    pub(super) fn update_caps(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &Culling) {
        let mut dirty = std::mem::take(&mut self.caps.dirty);
        // To see the seams open.
        if crate::dev::exp("nopatches") {
            dirty.clear();
        }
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
                let mesh = meshes.add(mesh);
                self.relight.cap_made(key, face, mesh.id());
                let mut child = commands.spawn((Name::new("Cap"), Mesh3d(mesh), aabb, NoAutoAabb, MeshMaterial3d(self.material.clone()), Transform::IDENTITY, Visibility::Inherited, ChildOf(chunk)));
                if key.level >= SHADOW_LEVELS {
                    child.insert(NotShadowCaster);
                }
                if culling.hides(key) {
                    child.insert(RenderLayers::layer(CULLED_LAYER));
                }
                parts.push(Part { entity: child.id(), triangles, bytes, tree: false, grass: false, object: None, seam: Some(face) });
            }
            Some(i) if !need => {
                let part = parts.remove(i);
                self.doomed.push((part.entity, mesh_of(handles, part.entity), OVERLAP_FRAMES));
                self.relight.cap_gone(key, face);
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
                let wall = commands.spawn((Name::new("Wall"), Mesh3d(meshes.add(mesh)), aabb, NoAutoAabb, MeshMaterial3d(self.material.clone()), node_transform(key), NotShadowCaster));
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
mod tests;
