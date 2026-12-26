//! Which groups of objects the camera sees (`atlas_visibility::objects`): trees, for now.
//!
//! Each frame [`super::cull_terrain`] says what is known of the chunks shown: from what height on
//! things there are in sight. A group's entity is hidden by a render layer of its own
//! ([`HIDDEN_LAYER`]), so the sun may still see it. Whatever puts objects into the world adds its
//! groups here, and keeps their numbers; how they are drawn, only it knows.

use bevy::{camera::visibility::RenderLayers, platform::collections::HashMap, prelude::*};

use atlas_visibility::objects::{Group, Lists};
use atlas_world::lod::NodeKey;

/// The render layer of hidden objects: the camera doesn't see it.
pub const HIDDEN_LAYER: usize = 3;

#[derive(Default)]
pub(crate) struct Objects {
    lists: Lists,
    entities: HashMap<u32, Entity>,
}

impl Objects {
    /// A new group and its entity, hidden or not. Its number.
    pub(crate) fn add(&mut self, commands: &mut Commands, group: Group, entity: Entity) -> u32 {
        let id = self.lists.add(group);
        self.entities.insert(id, entity);
        self.show(commands, id);
        id
    }

    /// A group goes; its entity is the caller's to despawn, as it is now. Whether it was drawn, and
    /// the group.
    pub(crate) fn remove(&mut self, id: u32) -> (bool, Group) {
        self.entities.remove(&id);
        (self.lists.draws(id), self.lists.remove(id))
    }

    pub(crate) fn draws(&self, id: u32) -> bool {
        self.lists.draws(id)
    }

    pub(crate) fn group(&self, id: u32) -> &Group {
        self.lists.group(id)
    }

    /// The chunks where objects may be in sight, and from what height on.
    pub(crate) fn from(&self) -> &HashMap<NodeKey, f32> {
        self.lists.from()
    }

    /// What is known of the chunks now. How many groups changed.
    pub(super) fn see(&mut self, commands: &mut Commands, from: HashMap<NodeKey, f32>) -> u32 {
        let mut changed = self.lists.see(from);
        changed.sort_unstable();
        changed.dedup();
        changed.iter().for_each(|id| self.show(commands, *id));
        changed.len() as u32
    }

    fn show(&self, commands: &mut Commands, id: u32) {
        let mut entity = commands.entity(self.entities[&id]);
        if self.lists.draws(id) {
            entity.try_remove::<RenderLayers>();
        } else {
            entity.try_insert(RenderLayers::layer(HIDDEN_LAYER));
        }
    }
}
