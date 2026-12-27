//! The light of trees (`docs/plans/graphics/lighting.md`, "Far chunks on disk and trees"): one
//! value a tree for the sun and one for the sky, taken at [`Tree::lit_at`].
//!
//! - **Sun:** the land test, times what rock leaves: the chunk's own ([`near`]) or edited rock
//!   up to [`EDIT_REACH`] toward the sun, whichever leaves less.
//! - **Sky:** a tree stands under open sky, or `place` wouldn't have it, but for what was built
//!   higher up than its chunk goes. Under such a roof light comes in from the sides, a level
//!   less a unit, 15 in all, as it does for the ground: with no way in, the tree is black.
//!
//! Of world position, edits, the node's level and its own rock alone, so light worked out again
//! after an edit ([`Shade::light`]) is what a build then gives.
//!
//! [`near`]: atlas_mesh::sun::near

#[cfg(test)]
mod tests;

use std::cell::RefCell;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::{sky, sun::near, Masks};

use super::{edited::{dug_top, highest_rock, light_box}, heights, Footprint, LandShadow, EDIT_REACH};
use crate::{edits::{bits::EditBits, BRICK}, foliage::{Tree, TreeLight}, generator::WorldGen, lod::NodeKey};

/// Trees from which on their node's whole footprint is quicker to ask (some 3 ms) than the four
/// columns round each (some 50 us).
const MANY: usize = 50;

/// Steps sky light goes before it is spent.
const SPREAD: i32 = sky::FULL as i32;
/// Columns a side of what it can come from.
const ROUND: i32 = 2 * SPREAD + 1;

/// The generator's heights over `TILE` columns a side.
const TILE: i32 = 8;
type Tile = [f32; (TILE * TILE) as usize];

/// 0 to 1 in 255ths.
fn in_255ths(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The edits that can change the light of a node's trees.
pub struct Shade<'a> {
    gen: &'a WorldGen,
    edits: &'a EditBits,
    /// [`light_box`]: a build knows of no edit outside it, so none counts.
    seen: (IVec3, IVec3),
    /// The bricks in it with edited rock: their samples, `lo..=hi`.
    rock: Vec<(IVec3, IVec3)>,
    /// Heights asked so far: only under roofs are any.
    heights: RefCell<HashMap<IVec2, Tile>>,
}

impl<'a> Shade<'a> {
    /// `edits`: all in the node's [`light_box`], at least.
    pub fn over(key: NodeKey, gen: &'a WorldGen, edits: &'a EditBits) -> Self {
        let seen = light_box(key);
        let rock = edits.bricks().filter(|(_, bits)| bits.solid.iter().any(|row| *row != 0)).map(|(b, _)| (b * BRICK, b * BRICK + BRICK - 1));
        let rock = rock.filter(|(lo, hi)| hi.cmpge(seen.0).all() && lo.cmplt(seen.1).all()).collect();
        Shade { gen, edits, seen, rock, heights: RefCell::default() }
    }

    /// The light of `tree`, whose `light.near` holds; the land lets `land` past to it.
    pub fn light(&self, tree: &Tree, land: f32) -> TreeLight {
        let near = tree.light.near;
        let own = near as f32 / 255.0;
        if self.rock.is_empty() {
            return TreeLight { near, sun: in_255ths(land * own), sky: 255 };
        }
        let at = tree.lit_at();
        TreeLight { near, sun: in_255ths(land * self.past_rock(at).min(own)), sky: in_255ths(self.sky(at.floor().as_ivec3()) as f32 / SPREAD as f32) }
    }

    fn is_edited_rock(&self, p: IVec3) -> bool {
        self.edits.solid(p) == Some(true)
    }

    /// The share of the open samples round `at` whose ray toward the sun meets no edited rock,
    /// the nearer the more.
    fn past_rock(&self, at: Vec3) -> f32 {
        let c = at.floor().as_ivec3();
        // From how many steps on, and up to how many, the eight rays may meet each brick.
        let steps = |(lo, hi): &(IVec3, IVec3)| {
            let first = (c.x - hi.x).max(lo.y - c.y - 1).max(lo.z - c.z - 1).max(0);
            let last = (c.x + 1 - lo.x).min(hi.y - c.y).min(hi.z - c.z).min(EDIT_REACH as i32);
            (first <= last).then_some((first, last))
        };
        let spans: Vec<(i32, i32)> = self.rock.iter().filter_map(steps).collect();
        if spans.is_empty() {
            return 1.0;
        }
        let f = at - at.floor();
        let (mut lit, mut open) = (0.0, 0.0);
        for corner in 0..8 {
            let d = IVec3::new(corner & 1, corner >> 1 & 1, corner >> 2);
            let p = c + d;
            if self.is_edited_rock(p) {
                continue;
            }
            let share = Vec3::select(d.cmpeq(IVec3::ONE), f, 1.0 - f).element_product().max(1e-4);
            let dark = spans.iter().any(|&(first, last)| (first.max(1)..=last).any(|k| self.is_edited_rock(p + IVec3::new(-k, k, k))));
            open += share;
            lit += if dark { 0.0 } else { share };
        }
        if open > 0.0 { lit / open } else { 0.0 }
    }

    /// The highest edited rock of each column round `at`, x first; `i32::MIN` where there is none.
    fn roofs(&self, at: IVec3) -> Vec<i32> {
        let from = at.xz() - SPREAD;
        let mut roofs = vec![i32::MIN; (ROUND * ROUND) as usize];
        for (lo, hi) in &self.rock {
            if hi.xz().cmplt(from).any() || lo.xz().cmpge(from + ROUND).any() || hi.y < at.y - SPREAD {
                continue;
            }
            for z in lo.z.max(from.y)..=hi.z.min(from.y + ROUND - 1) {
                for x in lo.x.max(from.x)..=hi.x.min(from.x + ROUND - 1) {
                    if let Some(y) = (lo.y..=hi.y).rev().find(|&y| self.is_edited_rock(IVec3::new(x, y, z))) {
                        let roof = &mut roofs[(x - from.x + ROUND * (z - from.y)) as usize];
                        *roof = y.max(*roof);
                    }
                }
            }
        }
        roofs
    }

    /// The generator's height at world `(x, z)`.
    fn height(&self, column: IVec2) -> f32 {
        let (tile, l) = (column.div_euclid(IVec2::splat(TILE)), column.rem_euclid(IVec2::splat(TILE)));
        let mut known = self.heights.borrow_mut();
        let tile = known.entry(tile).or_insert_with(|| {
            let places: [Vec2; (TILE * TILE) as usize] = std::array::from_fn(|i| (tile * TILE + IVec2::new(i as i32 % TILE, i as i32 / TILE)).as_vec2());
            let mut found = Vec::with_capacity(places.len());
            heights(self.gen, &places, &mut found);
            found.try_into().expect("a height for every place")
        });
        tile[(l.x + TILE * l.y) as usize]
    }

    /// The sky light of the open sample `at`, of [`SPREAD`].
    fn sky(&self, at: IVec3) -> i32 {
        let covered = |(lo, hi): &(IVec3, IVec3)| hi.y > at.y && at.xz().cmpge(lo.xz()).all() && at.xz().cmple(hi.xz()).all();
        if !self.rock.iter().any(covered) {
            return SPREAD;
        }
        let roofs = self.roofs(at);
        let from = at.xz() - SPREAD;
        let index = |c: IVec2| (c.x - from.x + ROUND * (c.y - from.y)) as usize;
        // How far it is at least to where sky light falls, in a column under this top.
        let far = |c: IVec2, top: i32| (c - at.xz()).abs().element_sum() + (top.saturating_sub(at.y) + 1).max(0);
        let columns = || (0..ROUND * ROUND).map(|i| from + IVec2::new(i % ROUND, i / ROUND));
        if roofs[index(at.xz())] <= at.y {
            return SPREAD;
        }
        if columns().all(|c| far(c, roofs[index(c)]) >= SPREAD) {
            return 0;
        }
        self.flood(at, |c| roofs[index(c)])
    }

    /// [`Self::sky`] by going out from `at` through open samples to the nearest that nothing is
    /// over; `roof` is a column's highest edited rock.
    fn flood(&self, at: IVec3, roof: impl Fn(IVec2) -> i32) -> i32 {
        let rock = |p: IVec3| self.edits.solid(p).unwrap_or_else(|| p.y <= highest_rock(self.height(p.xz())));
        let under_sky = |p: IVec3| {
            let height = self.height(p.xz());
            let ground = dug_top(self.edits, p.xz(), height).map_or(highest_rock(height), |top| top.floor() as i32);
            roof(p.xz()) < p.y && ground < p.y
        };
        let index = |p: IVec3| {
            let l = p - at + SPREAD;
            (l.x + ROUND * (l.y + ROUND * l.z)) as usize
        };
        let mut been = vec![false; (ROUND * ROUND * ROUND) as usize];
        been[index(at)] = true;
        let mut here = vec![at];
        for level in (1..=SPREAD).rev() {
            if here.iter().any(|p| under_sky(*p)) {
                return level;
            }
            let mut next = Vec::new();
            for p in here {
                for way in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                    let p = p + way;
                    let seen = p.cmpge(self.seen.0).all() && p.cmplt(self.seen.1).all();
                    if seen && !std::mem::replace(&mut been[index(p)], true) && !rock(p) {
                        next.push(p);
                    }
                }
            }
            here = next;
        }
        0
    }
}

/// Lights the trees of node `key`, whose samples are `masks`; `land`: what the land lets past
/// to a world point.
pub fn light(trees: &mut [Tree], key: NodeKey, gen: &WorldGen, masks: &Masks, edits: &EditBits, land: impl Fn(Vec3) -> f32) {
    if trees.is_empty() {
        return;
    }
    let shade = Shade::over(key, gen, edits);
    let (origin, step) = (key.sample_origin().as_vec3(), key.step() as f32);
    for tree in trees {
        let at = tree.lit_at();
        tree.light.near = in_255ths(near(masks, (at - origin) / step));
        tree.light = shade.light(tree, land(at));
    }
}

/// Lights trees of node `key` while it isn't there: nothing is known of its own rock but what
/// the same trees had of it, if any of them are `known`.
pub fn light_alone(trees: &mut [Tree], key: NodeKey, gen: &WorldGen, edits: &EditBits, known: &[Tree]) {
    let shade = Shade::over(key, gen, edits);
    let dug = |column: IVec2, height: f32| dug_top(edits, column, height);
    let whole = (trees.len() >= MANY).then(|| LandShadow::new(gen, Footprint::node(key), Some(&dug)));
    for tree in trees {
        if let Some(k) = known.iter().find(|k| k.cell == tree.cell && k.root == tree.root) {
            tree.light.near = k.light.near;
        }
        let at = tree.lit_at();
        let land = match &whole {
            Some(shadow) => shadow.sun(at),
            None => LandShadow::new(gen, Footprint::round(key.level, at.xz()), Some(&dug)).sun(at),
        };
        tree.light = shade.light(tree, land);
    }
}
