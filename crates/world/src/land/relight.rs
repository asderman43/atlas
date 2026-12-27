//! Which chunks an edit gives another light though their ground stays, and what the graphics
//! card needs to write it (`docs/plans/graphics/lighting.md`, "Relighting after an edit"). Pure;
//! runs off the frame's thread, one [`Work`] at a time, in the order of the edits.
//!
//! [`Relighter`] keeps what makes the next edit cheap: the edited samples as bits, and `C` with
//! its heights ([`KeptShadow`]) for the footprints edited round lately. Every change of a sample
//! must come to it as part of a [`Work`], or it takes the change for old news.

#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use super::{edited::light_box, trees::Shade, Footprint, KeptShadow, EDIT_REACH, SOFT};
use crate::{edits::{bits::{BrickBits, EditBits, ROWS}, Overlay, BRICK}, foliage::Tree, generator::WorldGen, lod::NodeKey, terrain::STRIDE};
use atlas_voxel::APRON;

/// The coarsest level relit: chunks over it wait to be built again.
pub const LEVEL: u8 = 1;

/// Footprints whose heights are kept, those longest unused going first: some 140 KB each. A dig
/// is seen by about 13.
pub const KEPT: usize = 20;

/// A chunk that may need new light.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub key: NodeKey,
    /// The world box round its vertices.
    pub bounds: (Vec3, Vec3),
    /// Its light may lack more than this work's edits: relight it whatever they change.
    pub always: bool,
}

/// The trees of a chunk that may need new light, whether the chunk is there or not.
#[derive(Clone, Debug)]
pub struct TreeAsk {
    pub key: NodeKey,
    pub trees: Arc<[Tree]>,
}

/// Edits, and the chunks they may shade. All of `edits` in [`Work::reach`].
#[derive(Default)]
pub struct Work {
    pub edits: Overlay,
    /// The world boxes `lo..=hi` edited since the last work.
    pub changed: Vec<(IVec3, IVec3)>,
    pub asks: Vec<Ask>,
    pub trees: Vec<TreeAsk>,
}

impl Work {
    /// The world box `lo..hi` whose edits a work must bring.
    pub fn reach(changed: &[(IVec3, IVec3)], asks: &[Ask], trees: &[TreeAsk]) -> (IVec3, IVec3) {
        let boxes = changed.iter().map(|&(lo, hi)| (lo, hi + 1)).chain(asks.iter().map(|a| a.key).chain(trees.iter().map(|a| a.key)).map(light_box));
        let (lo, hi) = boxes.fold((IVec3::MAX, IVec3::MIN), |(a, b), (lo, hi)| (a.min(lo), b.max(hi)));
        // Whole bricks; and whole columns, as chunks under one another share their footprint.
        (lo.with_y(-4096) - BRICK, hi.with_y(4096) + BRICK)
    }
}

/// The light of a chunk to write anew.
#[derive(Clone, Debug)]
pub struct Relit {
    pub key: NodeKey,
    /// `C` as [`packed_land`]; chunks of one footprint share it.
    pub land: Arc<[u32]>,
    /// The world box `lo..hi` of the edited rock that may shade it, if any.
    pub rock: Option<(IVec3, IVec3)>,
}

/// What came of a [`Work`].
#[derive(Default)]
pub struct Plan {
    /// The solid bits of bricks not as they were, row `y + 16 z`, two rows a word.
    pub bricks: Vec<(IVec3, Box<[u32; ROWS / 2]>)>,
    pub relit: Vec<Relit>,
    /// The trees asked of that have other light now, all of their chunk's.
    pub trees: Vec<TreeAsk>,
    /// Footprints asked of the generator (3 ms each), and those only brought up to date.
    pub made: usize,
    pub renewed: usize,
    /// How long it took, if whoever ran it says so.
    pub work_ms: f64,
}

/// `C` in 16 bits, as the shader unpacks it: a 64th of a unit, from -256 (under the deepest
/// caves) to over the highest summit.
pub fn packed(c: f32) -> u16 {
    ((c + 256.0) * 64.0).round() as u16
}

struct Kept {
    shadow: KeptShadow,
    used: u64,
}

pub struct Relighter {
    gen: WorldGen,
    bits: EditBits,
    /// The saved chunks whose edits are in `bits`.
    saved: HashSet<IVec3>,
    /// The bricks with edited rock.
    rock: HashSet<IVec3>,
    land: HashMap<Footprint, Kept>,
    clock: u64,
}

impl Relighter {
    pub fn new(gen: WorldGen) -> Self {
        Relighter { gen, bits: EditBits::default(), saved: HashSet::default(), rock: HashSet::default(), land: HashMap::default(), clock: 0 }
    }

    /// What it keeps, in bytes: of the land, and of edits.
    pub fn bytes(&self) -> (usize, usize) {
        (self.land.values().map(|k| k.shadow.bytes()).sum(), self.bits.bricks().count() * (size_of::<BrickBits>() + 16))
    }

    /// `each(f, n)` calls `f` with 0 to `n - 1`, at once if it can.
    pub fn plan(&mut self, work: Work, each: impl Fn(&(dyn Fn(usize) + Sync), usize)) -> Plan {
        let Work { edits, changed, asks, trees } = work;
        let mut plan = Plan::default();
        if asks.is_empty() && trees.is_empty() && changed.is_empty() {
            return plan;
        }
        self.clock += 1;
        let touched: HashSet<IVec3> = changed.iter().flat_map(|&(lo, hi)| bricks_of(lo, hi)).collect();
        self.take_saved(&edits, &touched, &mut plan);
        // This session's that no work brought (made before there was any to relight).
        let strays: Vec<IVec3> = edits.session().filter(|b| !touched.contains(b) && self.bits.get(*b).is_none()).collect();
        for b in &strays {
            if let Some(brick) = EditBits::brick(&edits, *b, true) {
                self.put(*b, brick, true, &mut plan);
            }
        }
        if !strays.is_empty() {
            self.land.clear();
        }
        plan.made = self.make_land(asks.iter().map(|a| a.key).chain(trees.iter().map(|a| a.key)).map(Footprint::node), each);

        // The edits go in: bits first, then the columns under them.
        let mut boxes = Vec::new();
        let mut rock = Vec::new();
        for &b in &touched {
            let Some(now) = EditBits::brick(&edits, b, true) else { continue };
            let was = self.bits.get(b).unwrap_or(&BrickBits::NONE);
            let Some(whole) = differing(b, |i| was.edited[i] ^ now.edited[i] | was.solid[i] ^ now.solid[i]) else { continue };
            let solid = differing(b, |i| was.solid[i] ^ now.solid[i]);
            boxes.push(whole);
            rock.extend(solid);
            self.put(b, now, solid.is_some(), &mut plan);
        }
        let mut ranges: HashMap<Footprint, (f32, f32)> = HashMap::default();
        for (f, kept) in &mut self.land {
            for &(lo, hi) in &boxes {
                if let Some((lo, hi)) = kept.shadow.edited(&self.bits, lo, hi) {
                    let range = ranges.entry(*f).or_insert((lo, hi));
                    *range = (range.0.min(lo), range.1.max(hi));
                }
            }
        }
        plan.renewed = ranges.len();

        let mut lands: HashMap<Footprint, Arc<[u32]>> = HashMap::default();
        for ask in asks {
            let f = Footprint::node(ask.key);
            let (lo, hi) = ask.bounds;
            // Over `C` a point is in full light, a soft edge under it in none.
            let by_land = ranges.get(&f).is_some_and(|r| lo.y < r.1 && hi.y > r.0 - SOFT);
            let by_rock = || rock.iter().any(|&(a, b)| shades(a, b, ask.bounds, ask.key.step()));
            if !(ask.always || by_land || by_rock()) {
                continue;
            }
            let near = self.rock.iter().map(|b| (b * BRICK, b * BRICK + BRICK - 1)).filter(|&(a, b)| shades(a, b, ask.bounds, ask.key.step()));
            let near = near.fold(None, |all: Option<(IVec3, IVec3)>, (a, b)| Some(all.map_or((a, b + 1), |(lo, hi)| (lo.min(a), hi.max(b + 1)))));
            let land = lands.entry(f).or_insert_with(|| packed_land(self.land[&f].shadow.casters()));
            plan.relit.push(Relit { key: ask.key, land: land.clone(), rock: near });
        }
        plan.trees = trees.into_iter().filter_map(|ask| self.relit_trees(ask)).collect();
        self.forget_land();
        plan
    }

    /// The trees as a build would light them now, if any has other light than it had.
    fn relit_trees(&self, TreeAsk { key, trees }: TreeAsk) -> Option<TreeAsk> {
        let (shade, land) = (Shade::over(key, &self.gen, &self.bits), &self.land[&Footprint::node(key)].shadow);
        let lit: Arc<[Tree]> = trees.iter().map(|t| Tree { light: shade.light(t, land.sun(t.lit_at())), ..*t }).collect();
        (lit != trees).then_some(TreeAsk { key, trees: lit })
    }

    /// Takes in the edits of saved chunks met for the first time. Bricks `touched` now are taken
    /// as they were saved: what this session did to them is this work's news.
    fn take_saved(&mut self, edits: &Overlay, touched: &HashSet<IVec3>, plan: &mut Plan) {
        let new: Vec<IVec3> = EditBits::saved_chunks(edits).filter(|c| !self.saved.contains(c)).collect();
        if new.is_empty() {
            return;
        }
        // A footprint kept was worked out without them.
        self.land.clear();
        let mut bricks = HashSet::new();
        for &c in &new {
            let lo = c * STRIDE as i32 + APRON as i32;
            bricks.extend(bricks_of(lo, lo + STRIDE as i32 - 1));
        }
        for b in bricks {
            if let Some(brick) = EditBits::brick(edits, b, !touched.contains(&b)) {
                self.put(b, brick, true, plan);
            }
        }
        self.saved.extend(new);
    }

    /// Keeps a brick, and sends its rock to the card if that changed.
    fn put(&mut self, b: IVec3, brick: BrickBits, changed: bool, plan: &mut Plan) {
        let has_rock = brick.solid.iter().any(|r| *r != 0);
        if changed && (has_rock || self.rock.contains(&b)) {
            let words = std::array::from_fn(|i| brick.solid[2 * i] as u32 | (brick.solid[2 * i + 1] as u32) << 16);
            plan.bricks.retain(|p| p.0 != b);
            plan.bricks.push((b, Box::new(words)));
        }
        if has_rock { self.rock.insert(b) } else { self.rock.remove(&b) };
        self.bits.put(b, brick);
    }

    /// Keeps the land of these footprints, as edited so far; how many weren't.
    fn make_land(&mut self, footprints: impl Iterator<Item = Footprint>, each: impl Fn(&(dyn Fn(usize) + Sync), usize)) -> usize {
        let mut new: Vec<Footprint> = Vec::new();
        for f in footprints {
            match self.land.get_mut(&f) {
                Some(kept) => kept.used = self.clock,
                None if !new.contains(&f) => new.push(f),
                None => {}
            }
        }
        let made: Vec<OnceLock<KeptShadow>> = new.iter().map(|_| OnceLock::new()).collect();
        each(&|i| _ = made[i].set(KeptShadow::new(&self.gen, new[i], &self.bits)), new.len());
        let used = self.clock;
        let made = made.into_iter().map(|m| Kept { shadow: m.into_inner().expect("each is made"), used });
        let n = new.len();
        self.land.extend(new.into_iter().zip(made));
        n
    }

    fn forget_land(&mut self) {
        while self.land.len() > KEPT {
            let oldest = self.land.iter().min_by_key(|(_, k)| k.used).map(|(f, _)| *f).expect("more than none");
            self.land.remove(&oldest);
        }
    }
}

/// `C` over a footprint ([`super::LandShadow::casters`]) as [`packed`], two columns a word.
pub fn packed_land(casters: &[f32]) -> Arc<[u32]> {
    casters.chunks(2).map(|c| packed(c[0]) as u32 | (c.get(1).map_or(0, |c| packed(*c)) as u32) << 16).collect()
}

/// The bricks meeting the world box `lo..=hi`.
fn bricks_of(lo: IVec3, hi: IVec3) -> impl Iterator<Item = IVec3> {
    let (lo, hi) = (lo.div_euclid(IVec3::splat(BRICK)), hi.div_euclid(IVec3::splat(BRICK)));
    (lo.z..=hi.z).flat_map(move |z| (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec3::new(x, y, z))))
}

/// The world box `lo..=hi` of brick `b`'s samples whose bit is set in `row(y + 16 z)`.
fn differing(b: IVec3, row: impl Fn(usize) -> u16) -> Option<(IVec3, IVec3)> {
    let mut found: Option<(IVec3, IVec3)> = None;
    for i in 0..ROWS {
        let bits = row(i);
        if bits != 0 {
            let (y, z) = (i as i32 % BRICK, i as i32 / BRICK);
            let (a, c) = (IVec3::new(bits.trailing_zeros() as i32, y, z), IVec3::new(15 - bits.leading_zeros() as i32, y, z));
            found = Some(found.map_or((a, c), |(lo, hi)| (lo.min(a), hi.max(c))));
        }
    }
    found.map(|(lo, hi)| (b * BRICK + lo, b * BRICK + hi))
}

/// Whether rock in the world box `lo..=hi` may shade a vertex in `bounds`: whether a ray toward
/// the sun from a sample next to one meets the box within an edit's reach.
fn shades(lo: IVec3, hi: IVec3, bounds: (Vec3, Vec3), step: i32) -> bool {
    let (from, to) = (bounds.0.floor().as_ivec3() - step, bounds.1.ceil().as_ivec3() + step);
    // From how many steps on, and up to how many, the box moved toward the sun meets the rock.
    let first = (from.x - hi.x).max(lo.y - to.y).max(lo.z - to.z);
    let last = (to.x - lo.x).min(hi.y - from.y).min(hi.z - from.z);
    first.max(0) <= last.min(EDIT_REACH as i32)
}
