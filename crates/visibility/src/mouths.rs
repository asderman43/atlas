//! Cave mouths: a node's open space split where caves open to the sky
//! (`docs/culling.md`, "Mouths").
//!
//! The sight walk ([`crate::sight`]) keeps one cone of directions a space. A
//! cave open to the air was one space with it, and the air is seen nearly every
//! way: so was the cave, and all it led to, from anywhere. In hills, where caves
//! have mouths, whole cave systems were drawn. Split, a cave is a space of its
//! own, and a line gets into it only through its mouth.
//!
//! - **Sky** is what is open straight up to the node's top, where that is a
//!   good part of the top ([`SKY_SHARE`]); the rest is **under**. Shafts and
//!   pieces under rock that lead to no face join what is round them.
//! - **A mouth** is where a cell has corners of both, of one open space
//!   unsplit: its box is the cells', by blocks of [`BLOCK`] cells.
//!
//! **Why it holds.** Any labelling would: a line of sight passes a chain of
//! cells, crossing from one to the next in a square with an empty corner of its
//! open space ([`crate::octants`]). Where one square has corners of one label
//! only and the next of the other only, they are both squares of the cell
//! between them, which so has corners of both: it is in a mouth, and the line
//! passes it. Labels that meet in no cell are joined by no line.

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_voxel::APRON;

use crate::{occlusion::CELLS, octants::Components};

/// Samples a side.
const SIDE: usize = CELLS + 1;

/// An open piece is sky if it holds this share of the node's top.
const SKY_SHARE: u32 = 4;

/// Cells a side of the blocks whose mouths are kept apart.
const BLOCK: u32 = 15;

/// A mouth: the two components it joins, and the box of its cells (first, one
/// past the last).
pub(crate) type Mouth = (u32, u32, UVec3, UVec3);

/// The components of a node's empty owned samples, sky and under kept apart,
/// and the mouths between them.
pub(crate) fn split(masks: &Masks) -> (Components, Vec<Mouth>) {
    let lo = UVec3::splat(APRON as u32);
    let whole = Components::of_box(masks, lo, CELLS);
    let owned = (u64::MAX >> (63 - CELLS)) << APRON;
    let empty: Vec<u64> = (0..SIDE * SIDE).map(|r| !masks.row(APRON + r % SIDE, APRON + r / SIDE) & owned).collect();
    // From the top down: open, and open above.
    let mut sky = empty.clone();
    for z in 0..SIDE {
        for y in (0..CELLS).rev() {
            sky[y + SIDE * z] &= sky[y + 1 + SIDE * z];
        }
    }
    let layers = |sky: &[u64]| [sky.to_vec(), empty.iter().zip(sky).map(|(e, s)| e & !s).collect()];
    if sky.iter().all(|&r| r == 0) || sky == empty {
        return (whole, Vec::new());
    }
    // Small at the top: a shaft, part of its cave. Under rock but on no face: an
    // overhang, part of the air (or a sealed pocket).
    let first = Components::of_layers(lo, CELLS, &layers(&sky));
    let mut top = vec![0u32; first.len()];
    for z in 0..SIDE {
        for (run, c) in first.row_runs(CELLS, z) {
            top[c as usize] += run.count_ones();
        }
    }
    for z in 0..SIDE {
        for y in 0..SIDE {
            let row = &mut sky[y + SIDE * z];
            let was = *row;
            for (run, c) in first.row_runs(y, z) {
                if run & was != 0 && top[c as usize] * SKY_SHARE < (SIDE * SIDE) as u32 {
                    *row &= !run;
                } else if run & was == 0 && first.faces[c as usize] == 0 {
                    *row |= run;
                }
            }
        }
    }
    let comps = Components::of_layers(lo, CELLS, &layers(&sky));
    let mouths = mouths(&comps, &whole, &empty, &sky);
    if mouths.is_empty() {
        return (whole, mouths);
    }
    (comps, mouths)
}

fn mouths(comps: &Components, whole: &Components, empty: &[u64], sky: &[u64]) -> Vec<Mouth> {
    let mut found: HashMap<(u32, u32, UVec3), (UVec3, UVec3)> = HashMap::default();
    for z in 0..CELLS {
        for y in 0..CELLS {
            // The cells of this row with a corner of each.
            let rows = [y + SIDE * z, y + 1 + SIDE * z, y + SIDE * (z + 1), y + 1 + SIDE * (z + 1)];
            let corners = |of: &dyn Fn(usize) -> u64| {
                let r = rows.iter().fold(0, |a, &row| a | of(row));
                r | r >> 1
            };
            let mut both = (corners(&|r| sky[r]) & corners(&|r| empty[r] & !sky[r])) >> APRON & ((1 << CELLS) - 1);
            while both != 0 {
                let cell = UVec3::new(both.trailing_zeros(), y as u32, z as u32);
                both &= both - 1;
                // Its empty corners: component, unsplit component, whether sky.
                let at = |k: u32| {
                    let p = cell + UVec3::new(k & 1, k >> 1 & 1, k >> 2);
                    let c = comps.at(p)?;
                    Some((c, whole.at(p)?, sky[p.y as usize + SIDE * p.z as usize] >> (APRON as u32 + p.x) & 1 != 0))
                };
                for a in (0..8).filter_map(at).filter(|a| a.2) {
                    for b in (0..8).filter_map(at).filter(|b| !b.2 && b.1 == a.1) {
                        let (lo, hi) = found.entry((a.0, b.0, cell / BLOCK)).or_insert((cell, cell + 1));
                        *lo = lo.min(cell);
                        *hi = hi.max(cell + 1);
                    }
                }
            }
        }
    }
    let mut out: Vec<Mouth> = found.into_iter().map(|((a, b, _), (lo, hi))| (a, b, lo, hi)).collect();
    out.sort_unstable_by_key(|(a, b, lo, _)| (*a, *b, lo.to_array()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{occlusion::tests::buffer, regions::SampleSpaces};

    fn masks(solid: impl Fn(usize, usize, usize) -> bool) -> Masks {
        Masks::of_buffer(&buffer(solid))
    }

    /// A hillside (rock up to 40) with a cave along x at 10..14 that opens up
    /// a slope to the air: a space of its own, joined at its mouth; without the
    /// slope, no mouth.
    #[test]
    fn a_cave_is_split_from_the_air_at_its_mouth() {
        let cave = |x: usize, y: usize, z: usize| (10..14).contains(&y) && (30..34).contains(&z) && x < 40;
        // A way up at x 36..40: open to the sky from the cave's floor.
        let up = |x: usize, y: usize, z: usize| (36..40).contains(&x) && (30..34).contains(&z) && y >= 10;
        let with = SampleSpaces::of_masks(&masks(|x, y, z| y < 40 && !cave(x, y, z) && !up(x, y, z)));
        assert_eq!((with.spaces.len(), with.mouths.is_empty()), (2, false));
        for &(a, b, lo, hi) in &with.mouths {
            assert_ne!(a, b);
            // Where the cave runs into the way up, in cells.
            assert!(lo.x >= 32 && hi.x <= 36 && lo.y >= 7 && hi.y <= 13 && lo.z >= 27 && hi.z <= 33, "{lo}..{hi}");
        }
        // The air above leaves by the sides, not where the cave does.
        let cave_end = with.spaces.iter().filter(|s| s.faces[0].iter().any(|r| r & 0xffff != 0)).count();
        assert_eq!(cave_end, 1);
        let without = SampleSpaces::of_masks(&masks(|x, y, z| y < 40 && !cave(x, y, z)));
        assert_eq!((without.spaces.len(), without.mouths.len()), (2, 0));
    }

    /// What isn't a cave with a mouth is left whole: open air, an overhang
    /// that leads nowhere, a buried node with a shaft to its top.
    #[test]
    fn only_caves_with_mouths_are_split() {
        for (what, m) in [
            ("air", masks(|_, _, _| false)),
            ("overhang", masks(|x, y, z| y < 20 || (y == 30 && (20..40).contains(&x) && (20..40).contains(&z)))),
            ("shaft", masks(|x, y, z| !((30..34).contains(&x) && (30..34).contains(&z) && y > 10) && !((10..14).contains(&y) && (30..34).contains(&z)))),
        ] {
            let s = SampleSpaces::of_masks(&m);
            assert_eq!((s.spaces.len(), s.mouths.len()), (1, 0), "{what}");
        }
    }

    /// Over noise, the split components are the unsplit ones cut up: joined
    /// through the mouths they are the same again.
    #[test]
    fn mouths_join_what_was_split() {
        let mut seed = 7u64;
        for round in 0..12 {
            let mut next = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 40) as f32 / (1u32 << 24) as f32
            };
            let balls: Vec<(Vec3, f32)> = (0..60).map(|_| (Vec3::new(next(), next(), next()) * 64.0, 2.0 + 5.0 * next())).collect();
            let height = 20.0 + 35.0 * next();
            let m = masks(|x, y, z| {
                let p = Vec3::new(x as f32, y as f32, z as f32);
                (y as f32) < height && !balls.iter().any(|(c, r)| c.distance(p) < *r)
            });
            let whole = Components::of_box(&m, UVec3::splat(APRON as u32), CELLS);
            let (comps, mouths) = split(&m);
            let mut root: Vec<u32> = (0..comps.len() as u32).collect();
            loop {
                let before = root.clone();
                for &(a, b, ..) in &mouths {
                    let r = root[a as usize].min(root[b as usize]);
                    (root[a as usize], root[b as usize]) = (r, r);
                }
                if root == before {
                    break;
                }
            }
            let mut of: HashMap<u32, u32> = HashMap::default();
            let mut back: HashMap<u32, u32> = HashMap::default();
            for i in 0..SIDE.pow(3) {
                let p = UVec3::new((i % SIDE) as u32, (i / SIDE % SIDE) as u32, (i / (SIDE * SIDE)) as u32);
                match (whole.at(p), comps.at(p)) {
                    (Some(w), Some(c)) => {
                        let r = root[c as usize];
                        assert_eq!(*of.entry(w).or_insert(r), r, "round {round}: {p} cut off");
                        assert_eq!(*back.entry(r).or_insert(w), w, "round {round}: {p} joined to another");
                    }
                    (None, None) => {}
                    other => panic!("round {round}: {p} {other:?}"),
                }
            }
        }
    }
}
