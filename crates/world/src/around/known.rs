//! Which chunks' samples are to be had, and what of them is kept in RAM: not the samples (their
//! bits are on the graphics card), only what tells whether light gets past.

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{gaps::{Dim, Leaks}, Ground, LEVEL, REACH};
use crate::{generator::WorldGen, lod::NodeKey, terrain::{CHUNK, STRIDE}};
use atlas_mesh::{sky::Sky, Masks};
use atlas_voxel::APRON;

/// A chunk's rock, as far as light needs it here: 6 KB, and 12 bytes for each dim square of its border.
#[derive(Clone, Debug)]
pub struct Shape {
    /// Of its solid samples: two builds with the same have the same.
    pub(super) hash: u64,
    /// The highest solid sample of each column among those the chunk owns, by `x + 64 z`; 0 for
    /// none.
    tops: Box<[u8]>,
    /// Per z, the columns with one of these at or over each of [`ROWS`]: what is asked most.
    over: Box<[[u64; CHUNK]; 3]>,
    /// Per z, the columns open at the buffer's top.
    pub open_top: [u64; CHUNK],
    /// Where its border is dim, by the light of its build.
    pub(super) dim: Dim,
    /// The halves (as [`Around::sources`](super::Around::sources), a bit each) sky light could come
    /// from and make it lighter than its build did. None: nothing but cover can change it.
    pub takes: u64,
    /// Its build gave it no sky light at all.
    pub dark: bool,
}

/// The rows of a chunk over a region of its level, and over the buffer of the one below, start at;
/// and all of its own.
const ROWS: [usize; 3] = [APRON, CHUNK - STRIDE, REACH as usize + CHUNK - STRIDE];

impl Shape {
    /// `sky` is the light its build gave it.
    pub fn of(masks: &Masks, sky: &Sky, loss: u8) -> Shape {
        assert_eq!(masks.size(), CHUNK, "a chunk's buffer");
        let mut tops = vec![0u8; CHUNK * CHUNK].into_boxed_slice();
        for z in 0..CHUNK {
            let mut left = u64::MAX;
            for y in (APRON..APRON + STRIDE).rev() {
                let mut first = masks.row(y, z) & left;
                left &= !first;
                while first != 0 {
                    tops[first.trailing_zeros() as usize + CHUNK * z] = y as u8;
                    first &= first - 1;
                }
            }
        }
        let rows = (0..CHUNK * CHUNK).map(|i| masks.row(i % CHUNK, i / CHUNK));
        let hash = rows.fold(0x9e37_79b9_7f4a_7c15, |h: u64, r| (h.rotate_left(23) ^ r).wrapping_mul(0x2127_599b_f432_5c37));
        let over = |row: usize, z: usize| (0..CHUNK).filter(|x| tops[x + CHUNK * z] as usize >= row).fold(0, |bits, x| bits | 1 << x);
        let over = Box::new(ROWS.map(|row| std::array::from_fn(|z| over(row, z))));
        let dim = Dim::of(masks, sky, loss);
        Shape { hash, tops, over, open_top: std::array::from_fn(|z| !masks.row(CHUNK - 1, z)), takes: dim.halves(), dim, dark: sky.is_none() }
    }

    /// Per z, the columns with a solid sample at or over `row`, if that is kept.
    pub(super) fn over(&self, row: i32) -> Option<&[u64; CHUNK]> {
        ROWS.iter().position(|r| *r as i32 == row.max(APRON as i32)).map(|i| &self.over[i])
    }

    /// Whether a column has a solid sample at or over `row`.
    pub(super) fn is_over(&self, c: IVec2, row: i32) -> bool {
        self.tops[c.x as usize + CHUNK * c.y as usize] as i32 >= row.max(APRON as i32)
    }
}

/// What a chunk is.
#[derive(Clone, Debug)]
pub enum What {
    /// All rock, or all air.
    All(bool),
    Shape(Arc<Shape>),
}

impl What {
    pub fn hash(&self) -> u64 {
        match self {
            What::All(solid) => *solid as u64,
            What::Shape(shape) => shape.hash,
        }
    }

    /// Whether a chunk without a surface is other than the generator's height has it: a cave that
    /// fills it, a tower. Only such a one need be known.
    pub fn is_news(solid: bool, key: NodeKey, gen: &WorldGen, ground: &Ground) -> bool {
        let heights = ground.prepare(gen, key);
        let (lo, hi) = (key.min(), key.max() - 1);
        let at = |i: i32| lo.xz() + (hi - lo).xz() * IVec2::new(i % 5, i / 5) / 4;
        (0..25).any(|i| heights.solid(at(i).extend(if solid { hi.y } else { lo.y }).xzy()) != solid)
    }
}

/// The chunks known, of levels up to [`LEVEL`].
#[derive(Default)]
pub struct Known {
    of: HashMap<NodeKey, What>,
    /// Where light gets past the borders of each, once asked.
    leaks: HashMap<NodeKey, Arc<Leaks>>,
}

impl Known {
    /// Whether that is news: not known before, or as something else.
    pub fn insert(&mut self, key: NodeKey, what: What) -> bool {
        debug_assert!(key.level <= LEVEL, "{key:?}");
        let hash = what.hash();
        let news = self.of.insert(key, what).is_none_or(|had| had.hash() != hash);
        if news {
            self.ask_again_round(key);
        }
        news
    }

    pub fn remove(&mut self, key: NodeKey) -> Option<What> {
        let had = self.of.remove(&key);
        if had.is_some() {
            self.ask_again_round(key);
        }
        had
    }

    /// What was found of the chunks beside `key` holds no more; nor of those below it that were
    /// built dark, as it may cover them.
    fn ask_again_round(&mut self, key: NodeKey) {
        let (lo, hi) = (key.min(), key.max());
        let of = &self.of;
        self.leaks.retain(|k, _| {
            let beside = k.min().cmple(hi).all() && k.max().cmpge(lo).all();
            let below = || k.min().xz().cmple(hi.xz()).all() && k.max().xz().cmpge(lo.xz()).all() && k.min().y <= hi.y;
            !(beside || matches!(of.get(k), Some(What::Shape(s)) if s.dark) && below())
        });
    }

    pub fn get(&self, key: NodeKey) -> Option<&What> {
        self.of.get(&key)
    }

    pub fn keys(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.of.keys().copied()
    }

    pub fn len(&self) -> usize {
        self.of.len()
    }

    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// The highest world sample any of them owns over the columns `lo..hi`.
    pub(super) fn top(&self, lo: IVec2, hi: IVec2) -> i32 {
        let over = |k: &&NodeKey| k.min().xz().cmplt(hi).all() && k.max().xz().cmpgt(lo).all();
        self.of.keys().filter(over).map(|k| k.max().y - 1).max().unwrap_or(i32::MIN)
    }

    /// The chunk that holds world sample `p`, one of `level` first; noted in `saw`.
    pub(super) fn at(&self, p: IVec3, level: u8, saw: &mut Vec<(NodeKey, u64)>) -> Option<(NodeKey, &What)> {
        let (key, what) = self.find(p, level)?;
        if !saw.iter().any(|s| s.0 == key) {
            saw.push((key, what.hash()));
        }
        Some((key, what))
    }

    pub(super) fn find(&self, p: IVec3, level: u8) -> Option<(NodeKey, &What)> {
        [level, LEVEL - level].into_iter().find_map(|level| self.of.get_key_value(&NodeKey::holding(p, level))).map(|(key, what)| (*key, what))
    }

    /// Where light gets past the borders of a chunk, by the light of the builds.
    pub(super) fn leaks(&mut self, key: NodeKey, ground: &Ground) -> Arc<Leaks> {
        if let Some(leaks) = self.leaks.get(&key) {
            return leaks.clone();
        }
        let leaks = Arc::new(Leaks::of(key, self, ground));
        self.leaks.insert(key, leaks.clone());
        leaks
    }
}
