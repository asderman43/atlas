//! The tree and bush models: `assets/foliage/models.bin` and its pictures, as
//! `tools/foliage_maker/pack.py` writes them. Plain data, read once, for whoever asks:
//! build threads want the sizes, the card bake the triangles, Bevy the meshes.
//!
//! Twelve variants a kind (three habits by four seeds), each in a full and a middle shape.
//! A model is as large as a tree of scale 1: a unit of the file is a world unit.

use std::sync::OnceLock;

use bevy::prelude::*;

use atlas_world::foliage::{Kind, Tree};

use super::super::impostors::{kind_index, KINDS};

/// Outlines a kind, and shapes of each outline.
pub const HABITS: usize = 3;
pub const SEEDS: usize = 4;
pub const VARIANTS: usize = HABITS * SEEDS;

/// Texels per side of a picture.
pub const SIDE: usize = 128;

/// A vertex's flags: it takes the tree's tint and dryness; and its autumn.
pub const LEAF: u8 = 1;
pub const TURNS: u8 = 2;

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: [i8; 3],
    pub uv: Vec2,
    /// Its picture's place in [`Library::pictures`].
    pub layer: u8,
    /// How much the wind moves it, 0 to 255.
    pub sway: u8,
    /// Baked occlusion, 0 to 255 (linear).
    pub ao: u8,
    pub flags: u8,
}

pub struct Shape {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
}

pub struct Model {
    /// The farthest it goes from its trunk's foot sideways, its top and its lowest point.
    pub radius: f32,
    pub top: f32,
    pub bottom: f32,
    pub full: Shape,
    pub middle: Shape,
}

pub struct Library {
    /// The pictures' names (`assets/textures/foliage/<name>.png`).
    pub pictures: Vec<String>,
    /// Their texels, [`SIDE`]² of RGBA8 each.
    pub texels: Vec<Vec<u8>>,
    /// By kind ([`KINDS`]), then variant.
    pub models: Vec<Model>,
}

impl Library {
    pub fn model(&self, kind: Kind, variant: usize) -> &Model {
        &self.models[kind_index(kind) * VARIANTS + variant]
    }

    /// The model a tree is drawn with.
    pub fn of(&self, tree: &Tree) -> &Model {
        self.model(tree.kind, variant(tree.cell))
    }
}

/// Which of its kind's variants grows in `cell`: the same from every node and after every load.
pub fn variant(cell: IVec2) -> usize {
    let h = (cell.x as u32).wrapping_mul(0x9e37_79b9) ^ (cell.y as u32).wrapping_mul(0x85eb_ca6b);
    let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    ((h >> 16) as usize) % VARIANTS
}

/// The models, read at the first call. They are part of the game: without them it stops, saying
/// which file is wrong.
pub fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| load(&crate::asset_dir()).unwrap_or_else(|e| panic!("the tree models: {e}")))
}

fn load(assets: &std::path::Path) -> Result<Library, String> {
    let path = assets.join("foliage/models.bin");
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (pictures, models) = parse(&bytes).ok_or_else(|| format!("{}: not as tools/foliage_maker/pack.py writes it", path.display()))?;
    let texels = pictures
        .iter()
        .map(|name| {
            let path = assets.join(format!("textures/foliage/{name}.png"));
            let image = image::open(&path).map_err(|e| format!("{}: {e}", path.display()))?.into_rgba8();
            if image.dimensions() != (SIDE as u32, SIDE as u32) {
                return Err(format!("{}: not {SIDE} by {SIDE}", path.display()));
            }
            Ok(image.into_raw())
        })
        .collect::<Result<_, String>>()?;
    Ok(Library { pictures, texels, models })
}

/// The file's bytes not yet read.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    fn f32(&mut self) -> Option<f32> {
        self.bytes().map(f32::from_le_bytes)
    }

    fn shape(&mut self, pictures: usize) -> Option<Shape> {
        let (n, triangles) = (self.u32()? as usize, self.u32()? as usize);
        let vertices = (0..n)
            .map(|_| {
                let position = Vec3::new(self.f32()?, self.f32()?, self.f32()?);
                let [x, y, z, _] = self.bytes()?;
                let normal = [x, y, z].map(|v: u8| v as i8);
                let uv = Vec2::new(self.f32()?, self.f32()?);
                let [layer, sway, ao, flags] = self.bytes()?;
                (usize::from(layer) < pictures).then_some(Vertex { position, normal, uv, layer, sway, ao, flags })
            })
            .collect::<Option<Vec<_>>>()?;
        let indices: Vec<u16> = self.take(triangles * 6)?.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        indices.iter().all(|&i| usize::from(i) < n).then_some(Shape { vertices, indices })
    }
}

fn parse(bytes: &[u8]) -> Option<(Vec<String>, Vec<Model>)> {
    let mut r = Reader(bytes);
    if r.take(4)? != b"ATFM" || r.u32()? != 1 {
        return None;
    }
    let pictures = (0..r.u32()?)
        .map(|_| {
            let [n] = r.bytes()?;
            String::from_utf8(r.take(n.into())?.to_vec()).ok()
        })
        .collect::<Option<Vec<_>>>()?;
    let models = (0..KINDS.len() * VARIANTS)
        .map(|_| {
            let (radius, top, bottom) = (r.f32()?, r.f32()?, r.f32()?);
            Some(Model { radius, top, bottom, full: r.shape(pictures.len())?, middle: r.shape(pictures.len())? })
        })
        .collect::<Option<Vec<_>>>()?;
    r.0.is_empty().then_some((pictures, models))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_variants_each_with_a_simpler_middle_shape_inside_it() {
        let library = library();
        assert_eq!(library.models.len(), KINDS.len() * VARIANTS);
        for (i, m) in library.models.iter().enumerate() {
            let kind = KINDS[i / VARIANTS];
            assert!(!m.full.indices.is_empty() && !m.middle.indices.is_empty(), "{kind:?}");
            assert!(m.middle.indices.len() <= m.full.indices.len(), "{kind:?}");
            assert!(m.full.indices.len() / 3 <= 2200, "{kind:?}: {}", m.full.indices.len() / 3);
            for v in m.full.vertices.iter().chain(&m.middle.vertices) {
                let p = v.position;
                assert!(p.xz().length() <= m.radius + 1e-3 && p.y <= m.top + 1e-3 && p.y >= m.bottom - 1e-3, "{kind:?}: {p}");
            }
        }
    }

    #[test]
    fn a_cut_off_file_is_refused() {
        let bytes = std::fs::read(crate::asset_dir().join("foliage/models.bin")).unwrap();
        assert!(parse(&bytes).is_some());
        assert!(parse(&bytes[..bytes.len() - 1]).is_none());
    }

    #[test]
    fn neighbouring_cells_grow_every_variant() {
        let mut seen = [0; VARIANTS];
        for x in 0..40 {
            for z in 0..40 {
                seen[variant(IVec2::new(x, z))] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n > 60), "{seen:?}");
    }
}
