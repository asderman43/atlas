//! Far chunks as made of the generator, to and from bytes.

use bevy_math::prelude::*;

use atlas_mesh::{caps::Outline, chunk, packed::Indexes, sky::Sky, sun::Sun, Masks, Packed};
use atlas_voxel::VoxelBuffer;

use super::{codec::{decode, encode}, FarCache, FarChunk, FarSurface};
use crate::{
    edits::Overlay,
    foliage::{place, Felled, Kind, Tree, TreeLight},
    generator::WorldGen,
    lod::{node_buffer, BoundsCache, NodeKey},
    terrain::CHUNK,
};

fn surface(key: NodeKey, gen: &WorldGen, buffer: &VoxelBuffer) -> Option<FarSurface> {
    let masks = Masks::of_buffer(buffer);
    let light = Sky::of(&masks, true);
    // A sun that differs from vertex to vertex, to be kept as it is.
    let land = |p: Vec3| ((p.x + p.z) * 0.07).fract();
    let sun = Sun::of(&masks, &land);
    let ground = chunk::mesh(buffer, &masks, &light, &sun)?;
    let outlines = std::array::from_fn(|face| Outline::of(buffer, &masks, &light, &sun, face));
    let mut trees = place(gen, key, buffer, &Felled::default());
    // Each with a light of its own.
    trees.iter_mut().zip(0u8..=255).for_each(|(t, i)| t.light = TreeLight { near: i, sun: 255 - i, sky: i / 2 });
    Some(FarSurface { ground, outlines, trees })
}

/// A surface of one triangle, a few hundred bytes: for what tries every byte.
pub(super) fn small() -> FarSurface {
    let ground = Packed {
        positions: vec![[2.0, 2.0, 2.0], [3.0, 2.0, 2.0], [2.0, 3.0, 2.0]],
        normals: vec![[0, 0, 127, 1]; 3],
        weights: [vec![[255, 0, 0, 0]; 3], vec![[0; 4]; 3]],
        indexes: Indexes::U16(vec![0, 1, 2]),
        bounds: (Vec3::splat(2.0), Vec3::new(3.0, 3.0, 2.0)),
    };
    // One solid corner of the face: a corner and two crossings.
    let mut bytes = 1u64.to_le_bytes().to_vec();
    bytes.resize((CHUNK - 3) * 8, 0);
    for ends in [[200, 200], [200, 40], [200, 40]] {
        bytes.extend([ends[0], ends[1], 0, 100]);
    }
    let outline = Outline::from_bytes(&mut &bytes[..], CHUNK, 0).expect("a corner of rock");
    let mut outlines: [Option<Outline>; 6] = Default::default();
    outlines[0] = Some(outline);
    let root = Vec3::new(-1500.0, 20.0, 3000.0);
    let tree = Tree { cell: IVec2::new(-4, 8), root, kind: Kind::Acacia, scale: 1.2, yaw: 0.5, lean: Vec2::splat(0.02), tint: -0.3, dry: 0.4, autumn: 0.1, light: TreeLight { near: 200, sun: 90, sky: 17 } };
    FarSurface { ground, outlines, trees: vec![tree] }
}

#[test]
fn what_is_read_back_is_what_was_made() {
    let gen = WorldGen::default();
    let dir = std::env::temp_dir().join(format!("atlas-far-made-{}", std::process::id()));
    let cache = FarCache::new(dir.clone(), gen.seed, "0123456789abcdef");
    let (mut trees, mut surfaces) = (0, 0);
    for index in [IVec3::ZERO, IVec3::new(1, 0, -1), IVec3::new(-2, 0, 1)] {
        let key = NodeKey { level: 4, index };
        let buffer = node_buffer(key, &gen, &Overlay::default(), &BoundsCache::default()).expect("ground at sea level");
        let Some(made) = surface(key, &gen, &buffer) else { continue };
        surfaces += 1;
        trees += made.trees.len();
        let made = FarChunk::Surface(Box::new(made));
        assert_eq!(cache.write(key, &FarCache::encode(key, &made)), None);
        assert_eq!(cache.read(key).as_ref(), Some(&made), "{key:?}");
    }
    assert!(surfaces > 0 && trees > 0, "{surfaces} surfaces, {trees} trees: proves little");
    for chunk in [FarChunk::Air, FarChunk::Rock] {
        let key = NodeKey { level: 5, index: IVec3::new(3, -1, 3) };
        assert_eq!(cache.write(key, &FarCache::encode(key, &chunk)), None);
        assert_eq!(cache.read(key), Some(chunk));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Past the checksum too: bytes that are no chunk give nothing, and what is taken for one can be
/// closed off.
#[test]
fn no_bytes_make_the_reader_panic() {
    let key = NodeKey { level: 4, index: IVec3::new(-2, 0, 3) };
    let whole = encode(key, &FarChunk::Surface(Box::new(small())));
    assert!(decode(key, &whole).is_some());
    assert_eq!(decode(NodeKey { level: 4, index: IVec3::ZERO }, &whole), None, "another chunk's");
    for length in 0..whole.len() {
        assert_eq!(decode(key, &whole[..length]), None, "cut to {length}");
    }
    for at in 0..whole.len() {
        for flip in [1, 4, 0x80, 0xff] {
            let mut damaged = whole.clone();
            damaged[at] ^= flip;
            if let Some(FarChunk::Surface(s)) = decode(key, &damaged) {
                assert!(s.ground.indexes.iter().all(|i| i < s.ground.positions.len()), "byte {at}");
                s.outlines.iter().flatten().for_each(|o| _ = o.cap());
            }
        }
    }
}
