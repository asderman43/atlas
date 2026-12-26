//! What the harness asks of a method.

use std::time::Duration;

use bevy::math::Vec3;
use atlas_world::lod::NodeKey;

use super::world::{Known, World};

/// A frame: the chunks wanted, the eye, how it moves, and the time.
pub struct Look<'a> {
    pub world: &'a World,
    pub leaves: &'a [NodeKey],
    pub eye: Vec3,
    pub velocity: Vec3,
    pub now: f32,
}

pub trait Method {
    fn name(&self) -> String;
    /// Before the first frame: what the game would have at the end of loading.
    fn start(&mut self, look: &Look);
    /// A frame's work; what of it is off the frame, in the background.
    fn frame(&mut self, look: &Look) -> Duration;
    /// Chunks to build, the most pressing first.
    fn wants(&mut self, look: &Look) -> Vec<NodeKey>;
    /// A chunk was built: how long its metadata took.
    fn built(&mut self, key: NodeKey, known: &Known) -> Duration;
    /// Whether it has a chunk's mesh, and draws it.
    fn holds(&self, key: NodeKey) -> bool;
    fn draws(&self, key: NodeKey) -> bool;
    /// Bytes of all chunks' metadata; of tables and working memory.
    fn bytes(&self) -> (usize, usize);
    fn lines(&self) -> usize;
    /// Builds at once, as the game has it.
    fn at_once(&self) -> usize {
        16
    }
    /// What it knows of a chunk, for `why=1`.
    fn why(&self, _key: NodeKey) -> String {
        String::new()
    }
}
