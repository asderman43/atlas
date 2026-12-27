//! A node's trees as objects (`atlas_visibility::objects`), in the groups that are shown and
//! hidden as one: those that touch the same chunks. Each group is a merged mesh, or cards.
//!
//! This is how *trees* are drawn. Another kind may make instances of its groups; which of them show
//! is decided elsewhere (`src/visibility/objects.rs`).

use bevy::{camera::primitives::Aabb, prelude::*};

use atlas_visibility::objects::{groups, Group, Kind, Object};
use atlas_world::{foliage::Tree, lod::NodeKey};

use super::{
    impostors::{cards_mesh, kind_index, KINDS},
    trees::{add_tree, detail, foliage_mesh, widening, Builder},
};

/// Trees shown and hidden as one, their mesh in the node's local units.
pub struct TreeGroup {
    pub group: Group,
    pub mesh: Mesh,
    pub aabb: Aabb,
    pub triangles: usize,
}

/// A tree as node `key` draws it: a card if the kinds' `cards` extents are given.
pub fn tree_object(key: NodeKey, tree: &Tree, cards: Option<&[Vec2; KINDS.len()]>) -> Option<Object> {
    let wide = widening(key.level);
    if let Some(extents) = cards {
        let e = extents[kind_index(tree.kind)] * tree.scale;
        let side = Vec3::new(e.x * wide, 0.0, e.x * wide);
        return Object::boxed(Kind::Tree, key, tree.root, (tree.root - side, tree.root + side + Vec3::Y * e.y));
    }
    let mut b = Builder::default();
    add_tree(&mut b, tree, Vec3::ZERO, detail(key.level), wide);
    Object::new(Kind::Tree, key, tree.root, b.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| b.positions[i as usize])))
}

/// Node `key`'s trees in groups. Each tree is in one mesh only, whatever it touches.
pub fn tree_groups(key: NodeKey, trees: &[Tree], cards: Option<&[Vec2; KINDS.len()]>) -> Vec<TreeGroup> {
    groups_with(key, trees, cards, |_| true)
}

/// Of these groups, those with a tree in them that is `wanted`.
pub fn groups_with(key: NodeKey, trees: &[Tree], cards: Option<&[Vec2; KINDS.len()]>, wanted: impl Fn(&Tree) -> bool) -> Vec<TreeGroup> {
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
            if !mine.iter().any(&wanted) {
                return None;
            }
            let (mesh, aabb, triangles) = match cards {
                Some(extents) => cards_mesh(&mine, key.sample_origin().as_vec3(), key.step(), widening(key.level), extents)?,
                None => foliage_mesh(key, &mine, &[])?,
            };
            Some(TreeGroup { group, mesh, aabb, triangles })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::foliage::{impostors::{bake, ATTRIBUTE_CARD_CORNER, CARD_LEVEL}, trees::ATTRIBUTE_TREE_LIGHT};
    use bevy::mesh::VertexAttributeValues;
    use atlas_world::{
        edits::Overlay,
        foliage::{place, reaching, Felled, TreeLight},
        generator::WorldGen,
        lod::{node_buffer, BoundsCache, LEVELS},
    };

    /// The largest tree of every kind is within what trees may reach, at every level: one larger
    /// would never be drawn.
    #[test]
    fn no_tree_is_larger_than_trees_may_be() {
        let extents = bake().extents;
        for level in 0..LEVELS {
            for kind in KINDS {
                let tree = Tree { cell: IVec2::ZERO, root: Vec3::new(20.0, 20.0, 20.0), kind, scale: 1.35, yaw: 0.8, lean: Vec2::splat(0.0425), tint: 0.0, dry: 0.0, autumn: 0.0, light: TreeLight::OPEN };
                let key = NodeKey::holding(tree.root.as_ivec3(), level);
                assert!(tree_object(key, &tree, None).is_some(), "{kind:?} at level {level}");
                assert!(tree_object(key, &tree, Some(&extents)).is_some(), "{kind:?} at level {level}, a card");
            }
        }
    }

    /// A tree has one light, whether it is drawn as a mesh or as a card.
    #[test]
    fn a_trees_mesh_and_card_have_the_same_light() {
        let extents = bake().extents;
        let key = NodeKey { level: 4, index: IVec3::ZERO };
        for (kind, light) in KINDS.into_iter().zip([(0, 0), (0, 255), (255, 255), (255, 0), (37, 201), (128, 1), (1, 128)]) {
            let light = TreeLight { near: 77, sun: light.0, sky: light.1 };
            let tree = Tree { cell: IVec2::ZERO, root: Vec3::splat(30.0), kind, scale: 1.0, yaw: 0.8, lean: Vec2::ZERO, tint: 0.0, dry: 0.0, autumn: 0.0, light };
            let mesh = |level, cards| tree_groups(NodeKey { level, ..key }, &[tree], cards).remove(0).mesh;
            for level in [0, 3] {
                let mesh = mesh(level, None);
                let Some(VertexAttributeValues::Unorm8x4(got)) = mesh.attribute(ATTRIBUTE_TREE_LIGHT) else { panic!("a mesh without light") };
                assert!(got.len() == mesh.count_vertices() && got.iter().all(|l| l[..2] == [light.sun, light.sky]), "{kind:?} at level {level}: {got:?}");
            }
            let card = mesh(4, Some(&extents));
            let Some(VertexAttributeValues::Uint32(got)) = card.attribute(ATTRIBUTE_CARD_CORNER) else { panic!("a card without corners") };
            // As `cards.wesl` takes it apart.
            let apart = |c: u32| (c >> 8 & 255, c >> 16 & 255, (c >> 2 & 7) as usize);
            assert!(got.iter().all(|c| apart(*c) == (light.sun as u32, light.sky as u32, kind_index(kind))), "{kind:?}: {got:x?}");
        }
    }

    /// Every tree is in one mesh, once; and those of a chunk never built that reach into another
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
