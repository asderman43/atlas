//! A [`FarChunk`] and whose it is, as bytes (little endian), and back. Bytes that are not one give
//! `None`, whatever they are: every count is checked before anything is made of it.

use bevy_math::prelude::*;

use atlas_mesh::{caps::Outline, packed::Indexes, Packed};

use super::{FarChunk, FarSurface};
use crate::{
    foliage::{Kind, Tree, TreeLight},
    lod::NodeKey,
    terrain::CHUNK,
};

/// Bytes of a vertex, and of a tree.
const VERTEX: usize = 12 + 4 + 4 + 4;
const TREE: usize = 8 + 12 + 1 + 4 * 7 + 3;
/// The largest a tree grows (`forest::place`), with room to spare.
const LARGEST: f32 = 1.36;

pub(super) fn encode(key: NodeKey, chunk: &FarChunk) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(key.level);
    out.extend(key.index.to_array().iter().flat_map(|v| v.to_le_bytes()));
    match chunk {
        FarChunk::Air => out.push(0),
        FarChunk::Rock => out.push(1),
        FarChunk::Surface(s) => {
            out.push(2);
            ground(&s.ground, &mut out);
            for outline in &s.outlines {
                out.push(outline.is_some() as u8);
                if let Some(o) = outline {
                    o.to_bytes(&mut out);
                }
            }
            out.extend((s.trees.len() as u32).to_le_bytes());
            debug_assert!(s.trees.iter().all(|t| fits(t, key)), "a tree of {key:?} would be refused on reading, and the chunk made again each start: raise LARGEST");
            s.trees.iter().for_each(|t| tree(t, &mut out));
        }
    }
    out
}

/// The chunk of `key` in `bytes`.
pub(super) fn decode(key: NodeKey, bytes: &[u8]) -> Option<FarChunk> {
    let mut r = Reader(bytes);
    if r.u8()? != key.level || [r.i32()?, r.i32()?, r.i32()?] != key.index.to_array() {
        return None;
    }
    let chunk = match r.u8()? {
        0 => FarChunk::Air,
        1 => FarChunk::Rock,
        2 => {
            let ground = read_ground(&mut r)?;
            let mut outlines: [Option<Outline>; 6] = Default::default();
            for (face, outline) in outlines.iter_mut().enumerate() {
                *outline = match r.u8()? {
                    0 => None,
                    1 => Some(Outline::from_bytes(&mut r.0, CHUNK, face)?),
                    _ => return None,
                };
            }
            let count = r.count(TREE)?;
            let trees = (0..count).map(|_| read_tree(&mut r, key)).collect::<Option<Vec<_>>>()?;
            FarChunk::Surface(Box::new(FarSurface { ground, outlines, trees }))
        }
        _ => return None,
    };
    r.0.is_empty().then_some(chunk)
}

fn ground(g: &Packed, out: &mut Vec<u8>) {
    let wide = matches!(g.indexes, Indexes::U32(_));
    out.extend((g.positions.len() as u32).to_le_bytes());
    out.extend((g.indexes.len() as u32).to_le_bytes());
    out.push(wide as u8);
    out.extend([g.bounds.0, g.bounds.1].iter().flat_map(|v| v.to_array()).flat_map(f32::to_le_bytes));
    out.extend(g.positions.as_flattened().iter().flat_map(|v| v.to_le_bytes()));
    out.extend(g.normals.iter().flatten().map(|&v| v as u8));
    out.extend_from_slice(g.weights[0].as_flattened());
    out.extend_from_slice(g.weights[1].as_flattened());
    match &g.indexes {
        Indexes::U16(i) => out.extend(i.iter().flat_map(|v| v.to_le_bytes())),
        Indexes::U32(i) => out.extend(i.iter().flat_map(|v| v.to_le_bytes())),
    }
}

fn read_ground(r: &mut Reader) -> Option<Packed> {
    let (vertices, indexes) = (r.u32()? as usize, r.u32()? as usize);
    let wide = match r.u8()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let bounds = (r.vec3()?, r.vec3()?);
    if vertices == 0 || indexes == 0 || indexes % 3 != 0 || !bounds.0.cmple(bounds.1).all() || (!wide && vertices > 1 << 16) {
        return None;
    }
    // All of it is there before room for any of it is made.
    let each = if wide { 4 } else { 2 };
    let whole = vertices.checked_mul(VERTEX)?.checked_add(indexes.checked_mul(each)?)?;
    if r.0.len() < whole {
        return None;
    }
    let positions: Vec<[f32; 3]> = r.take(vertices * 12)?.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect::<Vec<_>>().as_chunks::<3>().0.to_vec();
    if positions.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let normals = r.take(vertices * 4)?.as_chunks::<4>().0.iter().map(|n| n.map(|v| v as i8)).collect();
    let weights = [r.take(vertices * 4)?.as_chunks::<4>().0.to_vec(), r.take(vertices * 4)?.as_chunks::<4>().0.to_vec()];
    let bytes = r.take(indexes * each)?;
    let indexes = if wide {
        Indexes::U32(bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect())
    } else {
        Indexes::U16(bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())
    };
    if indexes.iter().any(|i| i >= vertices) {
        return None;
    }
    Some(Packed { positions, normals, weights, indexes, bounds })
}

/// A kind's number in a file. (A new kind has to be given one here, and in [`kind_of`].)
fn number(kind: Kind) -> u8 {
    match kind {
        Kind::Broadleaf => 0,
        Kind::Conifer => 1,
        Kind::Birch => 2,
        Kind::Snag => 3,
        Kind::Bush => 4,
        Kind::Cactus => 5,
        Kind::Acacia => 6,
    }
}

fn kind_of(number: u8) -> Option<Kind> {
    [Kind::Broadleaf, Kind::Conifer, Kind::Birch, Kind::Snag, Kind::Bush, Kind::Cactus, Kind::Acacia].get(number as usize).copied()
}

fn tree(t: &Tree, out: &mut Vec<u8>) {
    out.extend(t.cell.to_array().iter().flat_map(|v| v.to_le_bytes()));
    out.extend(t.root.to_array().iter().flat_map(|v| v.to_le_bytes()));
    out.push(number(t.kind));
    out.extend([t.scale, t.yaw, t.lean.x, t.lean.y, t.tint, t.dry, t.autumn].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([t.light.near, t.light.sun, t.light.sky]);
}

/// Whether a tree may be node `key`'s: rooted in it, and no larger than trees grow.
fn fits(t: &Tree, key: NodeKey) -> bool {
    let inside = t.root.cmpge(key.min().as_vec3()).all() && t.root.cmple(key.max().as_vec3()).all();
    inside && t.scale > 0.0 && t.scale <= LARGEST && t.lean.abs().max_element() <= 1.0
}

fn read_tree(r: &mut Reader, key: NodeKey) -> Option<Tree> {
    let cell = IVec2::new(r.i32()?, r.i32()?);
    let root = r.vec3()?;
    let kind = kind_of(r.u8()?)?;
    let [scale, yaw, x, z, tint, dry, autumn] = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
    let light = TreeLight { near: r.u8()?, sun: r.u8()?, sky: r.u8()? };
    let tree = Tree { cell, root, kind, scale, yaw, lean: Vec2::new(x, z), tint, dry, autumn, light };
    fits(&tree, key).then_some(tree)
}

/// What is left to read.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }

    fn four(&mut self) -> Option<[u8; 4]> {
        self.take(4)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.four().map(u32::from_le_bytes)
    }

    fn i32(&mut self) -> Option<i32> {
        self.four().map(i32::from_le_bytes)
    }

    /// A finite number: anything else is no chunk's.
    fn f32(&mut self) -> Option<f32> {
        self.four().map(f32::from_le_bytes).filter(|v| v.is_finite())
    }

    fn vec3(&mut self) -> Option<Vec3> {
        Some(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    /// How many things of `each` bytes follow; `None` if there isn't room for them.
    fn count(&mut self, each: usize) -> Option<usize> {
        let count = self.u32()? as usize;
        (count.checked_mul(each)? <= self.0.len()).then_some(count)
    }
}
