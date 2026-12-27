//! A node's trees as objects (`atlas_visibility::objects`), in the groups that are shown and
//! hidden as one: those that touch the same chunks. Each group is instances of the models
//! (`models`), or far out a merged mesh of cards.
//!
//! This is how *trees* are drawn; which groups show is decided elsewhere
//! (`src/visibility/objects.rs`).

use bevy::{camera::primitives::Aabb, prelude::*};

use atlas_visibility::objects::{groups, Group, Kind, Object};
use atlas_world::{foliage::Tree, lod::NodeKey};

use super::{
    impostors::{cards_mesh, kind_index, KINDS},
    models::{
        instances::{bounds, instance},
        library::library,
        Instance,
    },
    trees::widening,
};

/// What a group is drawn as.
// (A mesh is large, and moved once: boxing it would only add an allocation.)
#[allow(clippy::large_enum_variant)]
pub enum Drawn {
    /// One mesh of cards.
    Cards(Mesh),
    /// An entity a tree (`models::instances`).
    Models(Vec<Instance>),
}

/// Trees shown and hidden as one.
pub struct TreeGroup {
    pub group: Group,
    pub drawn: Drawn,
    /// Its box in the node's local units.
    pub aabb: Aabb,
    /// Triangles when seen from afar.
    pub triangles: usize,
}

/// A tree as node `key` draws it: a card if the kinds' `cards` extents are given.
pub fn tree_object(key: NodeKey, tree: &Tree, cards: Option<&[Vec2; KINDS.len()]>) -> Option<Object> {
    let wide = widening(key.level);
    let (lo, hi) = if let Some(extents) = cards {
        let e = extents[kind_index(tree.kind)] * tree.scale;
        let side = Vec3::new(e.x * wide, 0.0, e.x * wide);
        (tree.root - side, tree.root + side + Vec3::Y * e.y)
    } else {
        bounds(tree, library().of(tree), wide)
    };
    Object::boxed(Kind::Tree, key, tree.root, (lo, hi))
}

/// A group's instances, their box and their triangles.
fn models(key: NodeKey, trees: &[Tree]) -> (Drawn, Aabb, usize) {
    let wide = widening(key.level);
    let (origin, step) = (key.sample_origin().as_vec3(), key.step() as f32);
    let (lo, hi) = trees.iter().map(|t| bounds(t, library().of(t), wide)).fold((Vec3::MAX, Vec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    let instances: Vec<Instance> = trees.iter().map(|t| instance(key, t, wide)).collect();
    let triangles = instances.iter().map(Instance::triangles).sum();
    (Drawn::Models(instances), Aabb::from_min_max((lo - origin) / step, (hi - origin) / step), triangles)
}

/// Node `key`'s trees in groups. Each tree is in one group only, whatever it touches.
pub fn tree_groups(key: NodeKey, trees: &[Tree], cards: Option<&[Vec2; KINDS.len()]>) -> Vec<TreeGroup> {
    let (mut objects, mut of) = (Vec::with_capacity(trees.len()), Vec::with_capacity(trees.len()));
    for tree in trees {
        let object = tree_object(key, tree, cards);
        debug_assert!(object.is_some(), "a {:?} of scale {} at level {} is larger than trees may be", tree.kind, tree.scale, key.level);
        if let Some(o) = object {
            objects.push(o);
            of.push(*tree);
        }
    }
    groups(&objects)
        .into_iter()
        .filter_map(|(group, members)| {
            let mine: Vec<Tree> = members.into_iter().map(|i| of[i]).collect();
            let (drawn, aabb, triangles) = match cards {
                Some(extents) => {
                    let (mesh, aabb, triangles) = cards_mesh(&mine, key.sample_origin().as_vec3(), key.step(), widening(key.level), extents)?;
                    (Drawn::Cards(mesh), aabb, triangles)
                }
                None => models(key, &mine),
            };
            Some(TreeGroup { group, drawn, aabb, triangles })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::foliage::impostors::{bake, CARD_LEVEL};
    use atlas_world::{
        edits::Overlay,
        foliage::{place, reaching, Felled},
        generator::WorldGen,
        lod::{node_buffer, BoundsCache, LEVELS},
    };

    /// The largest tree of every kind is within what trees may reach, at every level: one larger
    /// would never be drawn.
    #[test]
    fn no_tree_is_larger_than_trees_may_be() {
        let extents = bake().extents;
        for level in 0..LEVELS {
            // (Cells enough to grow every variant.)
            for (kind, cell) in KINDS.into_iter().flat_map(|k| (0..64).map(move |c| (k, c))) {
                let tree = Tree { cell: IVec2::new(cell, 3 * cell), root: Vec3::new(20.0, 20.0, 20.0), kind, scale: 1.35, yaw: 0.8, lean: Vec2::splat(0.0425), tint: 0.0, dry: 0.0, autumn: 0.0 };
                let key = NodeKey::holding(tree.root.as_ivec3(), level);
                assert!(tree_object(key, &tree, None).is_some(), "{kind:?} at level {level}");
                assert!(tree_object(key, &tree, Some(&extents)).is_some(), "{kind:?} at level {level}, a card");
            }
        }
    }

    /// Every tree is in one group, once; and those of a chunk never built that reach into another
    /// are all found by their own few columns, as they are drawn.
    #[test]
    fn trees_that_reach_out_are_found_without_building() {
        let gen = WorldGen::default();
        let extents = bake().extents;
        let (mut out, mut all) = (0, 0);
        for (n, level) in [0, 0, 1, 2, 4].into_iter().enumerate() {
            let at = NodeKey::holding(IVec3::new(-795, gen.shape(-795.0, -194.0).height as i32, -194), level);
            for i in 0..18 {
                let key = NodeKey { level, index: at.index + IVec3::new(i % 3 - 1 + 3 * n as i32, i / 9 - 1, i / 3 % 3 - 1) };
                let Some(buffer) = node_buffer(key, &gen, &Overlay::default(), &BoundsCache::default()) else { continue };
                let trees = place(&gen, key, &buffer, &Felled::default());
                let cards = (level >= CARD_LEVEL).then_some(&extents);
                let each: usize = trees.iter().map(|t| tree_groups(key, &[*t], cards).iter().map(|g| g.triangles).sum::<usize>()).sum();
                let groups = tree_groups(key, &trees, cards);
                assert_eq!(groups.iter().map(|g| g.triangles).sum::<usize>(), each, "{key:?}: a tree stored twice, or not at all");
                all += trees.len();
                // Into each chunk beside it, of its own level.
                for side in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                    let into = NodeKey { level, index: key.index + side };
                    let found = reaching(&gen, key, &[(into.min().as_vec3(), into.max().as_vec3())], widening(level), 0.4, &Overlay::default(), &Felled::default());
                    for t in trees.iter().filter(|t| tree_object(key, t, cards).unwrap().touches.contains(&into)) {
                        assert!(found.contains(t), "{key:?}: {t:?} reaches into {into:?} and isn't found");
                        out += 1;
                    }
                }
            }
        }
        assert!(out > 40 && all > 1000, "{out} of {all} trees reach out: too few to tell");
    }
}
