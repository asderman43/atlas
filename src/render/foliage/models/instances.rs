//! A group of trees ([`TreeInstances`]) and the entities that grow from it, one a tree and
//! shape, as its children.
//!
//! Whoever places a group treats it as one entity: what is seen of it (`RenderLayers`, set by
//! the culling) and its crossfade (`MeshTag`, set by the stream) are passed on to the children
//! here, as Bevy passes on neither.

use bevy::{
    camera::{
        primitives::Aabb,
        visibility::{NoAutoAabb, RenderLayers, VisibilityRange},
    },
    light::NotShadowCaster,
    mesh::MeshTag,
    prelude::*,
};

use atlas_world::{foliage::Tree, lod::NodeKey};

use super::{
    library::{library, variant, Model, VARIANTS},
    material::TreeModels,
};
use crate::render::foliage::impostors::kind_index;

/// Trees of level 0 change from the full shape to the middle one between these distances of
/// the camera from their root, both dithered. Level 1 and on have the middle one only.
const NEAR: (f32, f32) = (57.0, 63.0);

/// How far the wind and a lean take a tree past its model, in its own units.
const SLACK: f32 = 0.5;

/// One tree, in its node's local units.
#[derive(Clone, Copy, Debug)]
pub struct Instance {
    /// Its place in [`library`]'s models.
    model: u16,
    /// Drawn full close by (level 0).
    full: bool,
    transform: Transform,
    /// Its tint, dryness and autumn ([`look`]).
    look: u32,
}

/// A group's trees. The entity that has it is given their children.
#[derive(Component, Debug)]
pub struct TreeInstances(pub Vec<Instance>);

/// A child's own part of its tag.
#[derive(Component, Debug)]
pub struct Look(u32);

/// A tree's tint (-1..1), dryness and autumn (0..1) in the tag's upper 11 bits, as
/// `models.wesl` reads them.
fn look(tree: &Tree) -> u32 {
    let q = |v: f32, top: u32| (v.clamp(0.0, 1.0) * top as f32).round() as u32;
    q((tree.tint + 1.0) * 0.5, 15) << 21 | q(tree.dry, 7) << 25 | q(tree.autumn, 15) << 28
}

/// A child's tag: its look, and the group's crossfade (`stream.rs` `fade_tag`: the start in ms
/// plus 1, bit 31 when fading out) in units of 4 ms in the lower 20 bits, bit 20 when out.
fn tag(look: u32, group: Option<&MeshTag>) -> MeshTag {
    let fade = group.map_or(0, |t| t.value);
    if fade == 0 {
        return MeshTag::new(look);
    }
    let start = ((fade & 0x7fff_ffff) - 1) / 4 + 1;
    MeshTag::new(look | start | (fade >> 31) << 20)
}

/// A tree of node `key`, drawn `wide` times as wide as near by.
pub fn instance(key: NodeKey, tree: &Tree, wide: f32) -> Instance {
    let step = key.step() as f32;
    let lean = Vec3::new(tree.lean.x, 1.0, tree.lean.y).normalize();
    Instance {
        model: (kind_index(tree.kind) * VARIANTS + variant(tree.cell)) as u16,
        full: key.level == 0,
        transform: Transform {
            translation: (tree.root - key.sample_origin().as_vec3()) / step,
            rotation: Quat::from_rotation_arc(Vec3::Y, lean) * Quat::from_rotation_y(tree.yaw),
            scale: Vec3::new(wide, 1.0, wide) * (tree.scale / step),
        },
        look: look(tree),
    }
}

/// The box round a tree however it is turned, in the world.
pub fn bounds(tree: &Tree, model: &Model, wide: f32) -> (Vec3, Vec3) {
    let lean = tree.lean.abs() * model.top * tree.scale;
    let side = model.radius * tree.scale * wide;
    let side = Vec3::new(side + lean.x, 0.0, side + lean.y);
    (tree.root - side + Vec3::Y * model.bottom * tree.scale, tree.root + side + Vec3::Y * model.top * tree.scale)
}

impl Instance {
    /// Triangles of the shape drawn at a distance.
    pub fn triangles(&self) -> usize {
        library().models[usize::from(self.model)].middle.indices.len() / 3
    }
}

/// Gives each new group its children.
#[allow(clippy::type_complexity)]
pub fn grow(
    mut commands: Commands,
    models: Res<TreeModels>,
    groups: Query<(Entity, &TreeInstances, Option<&RenderLayers>, Option<&MeshTag>), Added<TreeInstances>>,
) {
    for (group, trees, layers, fade) in &groups {
        for tree in &trees.0 {
            let model = &library().models[usize::from(tree.model)];
            let r = model.radius + SLACK;
            let aabb = Aabb::from_min_max(Vec3::new(-r, model.bottom - SLACK, -r), Vec3::new(r, model.top + SLACK, r));
            let [full, middle] = &models.meshes[usize::from(tree.model)];
            let mut child = |mesh: &Handle<Mesh>, range: Option<VisibilityRange>, shadow: bool| {
                let mut child = commands.spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(models.material.clone()),
                    tree.transform,
                    aabb,
                    NoAutoAabb,
                    Look(tree.look),
                    tag(tree.look, fade),
                    ChildOf(group),
                ));
                if let Some(range) = range {
                    child.insert(range);
                }
                if let Some(layers) = layers {
                    child.insert(layers.clone());
                }
                if !shadow {
                    child.insert(NotShadowCaster);
                }
            };
            let range = |start: (f32, f32), end: (f32, f32)| VisibilityRange { start_margin: start.0..start.1, end_margin: end.0..end.1, use_aabb: false };
            if tree.full {
                child(full, Some(range((0.0, 0.0), NEAR)), true);
                child(middle, Some(range(NEAR, (1e6, 1e6))), true);
            } else {
                // (Level 1: trees cast shadows up to here, `stream.rs` `TREE_SHADOW_LEVELS`.)
                child(middle, None, true);
            }
        }
    }
}

/// Passes a group's layers and crossfade on to its children.
#[allow(clippy::type_complexity)]
pub fn pass_on(
    mut commands: Commands,
    changed: Query<Entity, (With<TreeInstances>, Or<(Changed<RenderLayers>, Changed<MeshTag>)>)>,
    mut shown_again: RemovedComponents<RenderLayers>,
    groups: Query<(&Children, Option<&RenderLayers>, Option<&MeshTag>), With<TreeInstances>>,
    looks: Query<&Look>,
) {
    let removed: Vec<Entity> = shown_again.read().collect();
    for group in changed.iter().chain(removed) {
        let Ok((children, layers, fade)) = groups.get(group) else { continue };
        for child in children.iter() {
            let Ok(look) = looks.get(child) else { continue };
            let mut child = commands.entity(child);
            child.try_insert(tag(look.0, fade));
            match layers {
                Some(layers) => child.try_insert(layers.clone()),
                None => child.try_remove::<RenderLayers>(),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_childs_tag_keeps_its_look_and_the_groups_fade() {
        let look = 0xffe0_0000;
        assert_eq!(tag(look, None), MeshTag::new(look));
        assert_eq!(tag(look, Some(&MeshTag::new(0))), MeshTag::new(look));
        let out = tag(look, Some(&MeshTag::new(3_600_001 | 1 << 31))).value;
        assert_eq!((out & 0x000f_ffff == 900_001, out >> 20 & 1, out & 0xffe0_0000), (true, 1, look));
    }

    /// A group gets a child a shape, which follow it out of sight, back, and through a fade.
    #[test]
    fn a_groups_children_follow_it() {
        let mut app = App::new();
        app.insert_resource(TreeModels { meshes: vec![Default::default(); library().models.len()], material: Handle::default() });
        app.add_systems(Update, (grow, pass_on).chain());
        let tree = Tree { cell: IVec2::ZERO, root: Vec3::ONE, kind: atlas_world::foliage::Kind::Birch, scale: 1.0, yaw: 0.0, lean: Vec2::ZERO, tint: 0.0, dry: 0.0, autumn: 0.0 };
        let trees = [0, 1].map(|level| instance(NodeKey { level, index: IVec3::ZERO }, &tree, 1.0));
        let group = app.world_mut().spawn((TreeInstances(trees.to_vec()), RenderLayers::layer(3))).id();
        app.update();
        let children: Vec<Entity> = app.world().get::<Children>(group).expect("children").to_vec();
        // Level 0: full and middle. Level 1: middle.
        assert_eq!(children.len(), 3);
        assert!(children.iter().all(|&c| app.world().get::<RenderLayers>(c) == Some(&RenderLayers::layer(3))));
        app.world_mut().entity_mut(group).remove::<RenderLayers>().insert(MeshTag::new(1));
        app.update();
        for &c in &children {
            assert!(app.world().get::<RenderLayers>(c).is_none());
            assert_eq!(app.world().get::<MeshTag>(c).unwrap().value & 0xf_ffff, 1);
        }
    }
}
