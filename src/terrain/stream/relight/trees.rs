//! Trees after an edit: those whose light it changed get meshes of their new light. Which ones,
//! the relighter's plan says (`atlas_world::land::trees`); the meshes are made in the plan's
//! task, and put in place here, on the frame. Of a chunk's trees only the groups with a changed
//! tree are made anew, and of the ground nothing. Trees whose chunk isn't there are relit too.

#[cfg(test)]
mod afresh;

use std::{sync::Arc, time::{Duration, Instant}};

use atlas_world::{foliage::Tree as Plant, land::{edited::light_box, relight::TreeAsk}, lod::NodeKey, terrain::CHUNK};
use bevy::{math::IVec3, platform::collections::{HashMap, HashSet}, prelude::*};

use super::{TerrainLod, What};
#[cfg(test)]
pub(crate) use afresh::Had;
use crate::{render::foliage::groups::{groups_with, TreeGroup}, visibility::Culling};

/// Of the frame's thread, for putting trees in place.
const BUDGET: Duration = Duration::from_millis(1);

/// The trees of a chunk in new light.
pub(super) struct Lit {
    key: NodeKey,
    /// What they were made from: others stand there if the chunk was built since.
    had: Arc<[Plant]>,
    trees: Arc<[Plant]>,
    /// The groups with a tree in other light.
    groups: Vec<TreeGroup>,
}

impl Lit {
    /// Of what a plan found; `asked` is what it was asked.
    pub(super) fn of(asked: &HashMap<NodeKey, Arc<[Plant]>>, TreeAsk { key, trees }: TreeAsk) -> Lit {
        let had = asked[&key].clone();
        let changed: HashSet<IVec2> = had.iter().zip(trees.iter()).filter(|(a, b)| a.light != b.light).map(|(_, b)| b.cell).collect();
        // (No cards: they are of levels that aren't relit.)
        let groups = groups_with(key, &trees, None, |t| changed.contains(&t.cell));
        Lit { key, had, trees, groups }
    }
}

/// The trees a plan is asked of: where an edit is in reach of a chunk's light (`meets`), or it is
/// to be relit whatever the edits change. Not where its own samples changed: it is built again.
pub(super) fn asks(trees: &HashMap<NodeKey, Arc<[Plant]>>, stale: &HashSet<NodeKey>, again: &HashMap<NodeKey, What>, meets: impl Fn((IVec3, IVec3)) -> bool) -> Vec<TreeAsk> {
    let asked = |key: &NodeKey| {
        let lo = key.sample_origin();
        let built_again = stale.contains(key) || meets((lo, lo + CHUNK as i32 * key.step()));
        !built_again && (again.get(key) == Some(&What::All) || meets(light_box(*key)))
    };
    trees.iter().filter(|(key, _)| asked(key)).map(|(key, trees)| TreeAsk { key: *key, trees: trees.clone() }).collect()
}

impl TerrainLod {
    fn put_lit_trees(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling) {
        let started = Instant::now();
        while started.elapsed() < BUDGET {
            let Some(Lit { key, had, trees, groups }) = self.relight.lit.pop_front() else { return };
            if !self.trees.get(&key).is_some_and(|t| Arc::ptr_eq(t, &had)) {
                continue;
            }
            self.trees.insert(key, trees);
            for group in groups {
                let same = |p: &super::super::Part| p.object.is_some_and(|id| *culling.objects.group(id) == group.group);
                // On its chunk's ground, or without it; one that was let go is made when it is asked for.
                let node = self.resident.get(&key).and_then(|r| r.entity);
                let on_ground = self.parts.get_mut(&key).and_then(|parts| Some(parts.swap_remove(parts.iter().position(same)?)));
                let (old, node, shown) = match on_ground {
                    Some(old) => (old, node, true),
                    None => match self.standing.take_one(key, same) {
                        Some(old) => (old, None, self.is_shown(key)),
                        None => continue,
                    },
                };
                self.replace_trees(handles, culling, vec![old]);
                let new = self.spawn_trees(commands, meshes, culling, key, vec![group], node, shown);
                self.relight.tree_meshes += new.len();
                match node {
                    Some(_) => self.parts.entry(key).or_default().extend(new),
                    None => self.standing.put(key, new),
                }
            }
        }
    }
}

/// After [`super::relight_terrain`].
pub(crate) fn relight_trees(mut commands: Commands, mut lod: ResMut<TerrainLod>, mut culling: ResMut<Culling>, mut meshes: ResMut<Assets<Mesh>>, handles: Query<&Mesh3d>) {
    lod.put_lit_trees(&mut commands, &mut meshes, &handles, &mut culling);
}
