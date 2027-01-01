//! The worlds in `tests-data/before-half/` were written by the code of commit 193cdff (64³ chunks,
//! a sample a unit): chunk (0, 0, -1) with a ball of radius 7 dug into the ground and a stone ball
//! of radius 6 built over it, and the untouched chunk (1, 0, -1), both visited; `v2/` by its
//! `Regions::write`, `v1/` the same chunks in the version-1 layout (no flags, no masks), and the
//! `world.bvs` beside them.

use std::path::PathBuf;

use atlas_voxel::{density_from_distance, Material, CROSSING};

use super::*;
use crate::{generator::WINDOW_CHUNKS, regions::Regions, save::SaveGame};

const EDITED: IVec3 = IVec3::new(0, 0, -1);
const PLAIN: IVec3 = IVec3::new(1, 0, -1);
/// The balls, in world units: centre, radius, and the fewest of the six ways out that meet a
/// surface.
const BALLS: [(IVec3, i32, usize); 2] = [(IVec3::new(18, 26, -42), 7, 3), (IVec3::new(44, 42, -16), 6, 6)];

fn fixtures() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests-data/before-half"))
}

/// How far from chunk sample `from` the surface is along `way`, in units, in a chunk of `n`³
/// samples `step` apart.
fn surface(samples: &[Sample], n: i32, step: i32, from: IVec3, way: IVec3, reach: i32) -> Option<f32> {
    let density = |k: i32| {
        let p = from + way * k;
        (p.min_element() >= 0 && p.max_element() < n).then(|| samples[(p.x + n * (p.y + n * p.z)) as usize].density() as f32)
    };
    let first = density(0)?;
    let mut before = first;
    for k in 1..=reach / step {
        let d = density(k)?;
        if (d > CROSSING) != (first > CROSSING) {
            return Some(((k - 1) as f32 + (CROSSING - before) / (d - before)) * step as f32);
        }
        before = d;
    }
    None
}

#[test]
fn an_old_world_loads_with_its_edits() {
    let gen = WorldGen::default();
    let save = SaveGame::read(&fixtures().join("world.bvs")).unwrap();
    for version in [1, 2] {
        let regions = Regions { dir: fixtures().join(format!("v{version}")) };
        let read = regions.read_all().unwrap();
        assert!(read.iter().all(|s| s.version == version) && read.len() == 2);
        let old = read.iter().find(|s| s.chunk == EDITED).unwrap();
        let (old, _) = decode_sized(&old.bytes, OLD_VOLUME).unwrap();

        let loaded = save.load(&gen, WINDOW_CHUNKS, &regions).unwrap();
        assert!(loaded.upgraded);
        assert_eq!(loaded.chunks, [EDITED, PLAIN].into_iter().collect(), "both were visited");
        assert_eq!(loaded.edits.saved().keys().collect::<Vec<_>>(), [EDITED], "v{version}: the untouched one is dropped");
        assert!(loaded.edits.saved().edited(EDITED));
        let new = loaded.edits.saved().samples(EDITED).unwrap();
        let mask = new.edited.as_ref().unwrap();

        // Outside the edits, the generator's own; and the edits are about the balls.
        let generated = chunk_samples(&gen, &EditStore::default(), EDITED);
        let base = EDITED * CHUNK_UNITS + ORIGIN;
        let then = generated_then(&gen, EDITED);
        for i in 0..VOLUME {
            let p = base + VOXEL * IVec3::new((i % STRIDE) as i32, (i / STRIDE % STRIDE) as i32, (i / (STRIDE * STRIDE)) as i32);
            if mask[i] {
                let was = EVERY * (i % STRIDE + OLD_STRIDE * (i / STRIDE % STRIDE + OLD_STRIDE * (i / (STRIDE * STRIDE))));
                assert!(old[was] != then[was], "v{version}: marked at {p}, but never changed");
                assert!(BALLS.iter().any(|(c, r, _)| (p - *c).abs().max_element() <= r + 3), "v{version}: an edit at {p}");
            } else {
                assert_eq!(new.samples[i], generated[i], "v{version}: at {p}");
            }
        }

        // The surfaces are where they were.
        for (centre, radius, fewest) in BALLS {
            let mut met = 0;
            for way in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                let from = centre - base;
                let was = surface(&old, OLD_STRIDE as i32, OLD_STEP, from / OLD_STEP, way, radius + 2);
                let is = surface(&new.samples, STRIDE as i32, VOXEL, from / VOXEL, way, radius + 2);
                match (was, is) {
                    (Some(a), Some(b)) => {
                        assert!((a - b).abs() <= 1.0, "v{version}: from {centre} along {way}, at {a} then, {b} now");
                        met += 1;
                    }
                    (None, None) => {}
                    _ => panic!("v{version}: from {centre} along {way}, {was:?} then, {is:?} now"),
                }
            }
            assert!(met >= fewest, "v{version}: {met} surfaces about {centre}");
        }
        // Dug where dug, built where built.
        let at = |c: IVec3| {
            let l = (c - base) / VOXEL;
            new.samples[l.x as usize + STRIDE * (l.y as usize + STRIDE * l.z as usize)]
        };
        assert!(!at(BALLS[0].0).is_solid());
        assert!(at(BALLS[1].0).is_solid() && at(BALLS[1].0).material() == Material::Stone);
    }
}

#[test]
fn marks_are_kept_on_every_second_sample() {
    let gen = WorldGen::default();
    // A sky chunk, which the generator leaves empty.
    let c = IVec3::new(0, 3, 0);
    let index = |x: usize, y: usize, z: usize| x + OLD_STRIDE * (y + OLD_STRIDE * z);
    let chunk = |marked: &[usize], version: u32| {
        let mut samples = vec![Sample::AIR; OLD_VOLUME];
        let mut mask = vec![false; OLD_VOLUME];
        for &i in marked {
            samples[i] = Sample::new(density_from_distance(1.0), Material::Stone);
            mask[i] = true;
        }
        SavedChunk { chunk: c, bytes: encode_edited(&samples, Some(&mask)), version, edited: true }
    };
    // Between today's samples: nothing of it to keep.
    assert_eq!(upgrade(&gen, vec![chunk(&[index(3, 4, 6), index(4, 5, 6), index(4, 4, 7)], 2)]).unwrap(), []);
    // On one: half as far in, by today's ramp.
    let out = upgrade(&gen, vec![chunk(&[index(4, 6, 8), index(5, 6, 8)], 2)]).unwrap();
    let (samples, mask) = crate::regions::decode_edited(&out[0].1.bytes).unwrap();
    let at = 2 + STRIDE * (3 + STRIDE * 4);
    assert_eq!(samples[at], Sample::new(density_from_distance(0.5), Material::Stone));
    assert_eq!(mask.unwrap().iter().enumerate().filter(|m| *m.1).map(|m| m.0).collect::<Vec<_>>(), [at]);
    // Today's are taken as they are, unread.
    let today = SavedChunk { chunk: c, bytes: vec![1, 2], version: 3, edited: false };
    assert_eq!(upgrade(&gen, vec![today]).unwrap(), [(c, Blob { bytes: vec![1, 2], edited: false })]);
    // A damaged one is an error, not a chunk lost without a word.
    assert!(upgrade(&gen, vec![SavedChunk { chunk: c, bytes: vec![1, 2], version: 2, edited: true }]).is_err());
}
