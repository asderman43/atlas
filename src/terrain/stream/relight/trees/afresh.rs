//! For tests with the streaming running: the trees' light after edits, held to a build's.

use atlas_world::{edits::EditStore, foliage::Tree, lod::NodeKey};
use bevy::{platform::collections::HashMap, prelude::*};

use super::TerrainLod;
use crate::{render::foliage::{groups::tree_groups, trees::ATTRIBUTE_TREE_LIGHT}, visibility::Culling};

/// Per chunk, the trees it last had.
pub(crate) type Had = HashMap<NodeKey, Vec<Tree>>;

/// Trees looked at, and those with other light than they had: of chunks that are there, and of
/// those that aren't.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Trees {
    pub(crate) there: (usize, usize),
    pub(crate) alone: (usize, usize),
}

impl TerrainLod {
    /// Panics unless every tree kept has the light a build would give it now, to the bit, and is
    /// drawn once; of a chunk that isn't there but for its own rock, where that isn't known.
    pub(crate) fn check_trees(&self, edits: &EditStore, what: &str, had: &mut Had) -> Trees {
        let mut found = Trees::default();
        for (&key, trees) in self.trees.iter().filter(|(k, _)| !self.is_beyond(**k) || !self.standing.is_stale(**k)) {
            let want = self.made_afresh(key, edits, None).trees;
            let count = if self.is_beyond(key) {
                for got in trees.iter() {
                    let want = want.iter().find(|t| t.cell == got.cell).unwrap_or_else(|| panic!("{what}: {key:?} has no {got:?}")).light;
                    let unknown = got.light.near == 255 && want.near < 255;
                    let same = got.light == want || unknown && got.light.sky == want.sky && got.light.sun >= want.sun;
                    assert!(same || got.light.near == want.near && got.light.sky == want.sky && got.light.sun.abs_diff(want.sun) <= 1, "{what}: {key:?} isn't there, and {got:?} would have {want:?}");
                }
                &mut found.alone
            } else {
                assert_eq!(trees[..], want[..], "{what}: {key:?}");
                let drawn: usize = self.parts[&key].iter().filter(|p| p.tree).map(|p| p.triangles).sum();
                assert_eq!(drawn, tree_groups(key, &want, None).iter().map(|g| g.triangles).sum::<usize>(), "{what}: {key:?} draws a tree twice, or not at all");
                &mut found.there
            };
            count.0 += trees.len();
            let before = had.insert(key, trees.to_vec()).unwrap_or_default();
            count.1 += before.iter().filter(|b| trees.iter().any(|t| t.cell == b.cell && t.light != b.light)).count();
        }
        eprintln!("{what}: {found:?}, {} tree meshes made for new light so far", self.relight.tree_meshes);
        found
    }

    /// Panics unless the meshes drawn have the light the kept trees have. In a world without a
    /// renderer, which would take the meshes away. How many there are.
    pub(crate) fn check_tree_meshes(&self, world: &World, what: &str) -> usize {
        let (culling, meshes) = (world.resource::<Culling>(), world.resource::<Assets<Mesh>>());
        let mut checked = 0;
        for (&key, trees) in &self.trees {
            let want = tree_groups(key, trees, None);
            for part in self.parts.get(&key).into_iter().flatten().chain(self.standing.of(key)).filter(|p| p.tree) {
                let group = culling.objects.group(part.object.expect("trees have a number"));
                let want = want.iter().find(|g| g.group == *group).unwrap_or_else(|| panic!("{what}: {key:?} draws {group:?}, and has no such trees"));
                let mesh = meshes.get(&world.get::<Mesh3d>(part.entity).expect("a mesh").0).expect("its mesh is there");
                let light = |m: &Mesh| m.attribute(ATTRIBUTE_TREE_LIGHT).expect("trees have light").get_bytes().to_vec();
                assert!(light(mesh) == light(&want.mesh), "{what}: trees of {key:?} are drawn in other light than they have (beyond: {}, stale: {})", self.is_beyond(key), self.standing.is_stale(key));
                checked += 1;
            }
        }
        checked
    }
}
