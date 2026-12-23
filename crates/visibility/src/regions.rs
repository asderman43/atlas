//! A node's open regions, from its masks (`docs/visibility.md`).
//!
//! A cell is open when a corner is empty (not rock: [`Masks::open`]), so
//! the surface counts as open and a region is never too tight. Each row of
//! owned cells along x splits into runs of open cells; a run joins every
//! run it overlaps in the row below (y − 1) and the row behind (z − 1), one
//! AND each, and union-find merges them. Labels are kept per run, a few a
//! row, not per cell.
//!
//! Regions are numbered by their first cell in x, then y, then z order, and
//! those that touch a face are the node's open spaces ([`Space`]) in that
//! order. The rest are sealed pockets ([`NO_SPACE`]).

use std::sync::Arc;

use bevy_math::UVec3;

use atlas_mesh::Masks;
use atlas_voxel::{VoxelBuffer, APRON};

use crate::{
    occlusion::{owned, Space, CELLS, FULL_ROW, NO_SPACE},
    graph::Mouth,
    mouths,
    octants::Components,
    pieces::{row_cells, row_pieces, PieceSet},
};

/// A node's open cells as runs, each with its region, and the regions'
/// spaces.
pub struct Regions {
    /// Per owned row (`y + CELLS z`), where its runs start in `runs`.
    starts: Box<[u32]>,
    /// Each run's cells: a bit per owned x.
    runs: Box<[u64]>,
    /// Each run's space: an index into `spaces`, or [`NO_SPACE`] (sealed).
    space: Box<[u16]>,
    /// The open spaces, in order.
    pub spaces: Arc<[Space]>,
}

impl std::fmt::Debug for Regions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Regions({} runs, {} spaces)", self.runs.len(), self.spaces.len())
    }
}

/// Union-find over runs, by index.
fn find(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let up = parent[parent[i as usize] as usize];
        parent[i as usize] = up;
        i = up;
    }
    i
}

fn union(parent: &mut [u32], a: u32, b: u32) {
    let (a, b) = (find(parent, a), find(parent, b));
    // The earlier run stays the root, so a region's root is its first run.
    if a < b {
        parent[b as usize] = a;
    } else if b < a {
        parent[a as usize] = b;
    }
}

impl Regions {
    /// From a buffer (for tests and tools; a build makes its masks once and
    /// calls [`Regions::of_masks`]).
    pub fn of_buffer(buffer: &VoxelBuffer) -> Regions {
        Regions::of_masks(&Masks::of_buffer(buffer))
    }

    /// From a chunk buffer's masks (`APRON` + 60 owned cells + `APRON`).
    pub fn of_masks(masks: &Masks) -> Regions {
        let mut starts = Vec::with_capacity(CELLS * CELLS + 1);
        let mut runs = Vec::new();
        for z in 0..CELLS {
            for y in 0..CELLS {
                starts.push(runs.len() as u32);
                let mut bits = owned(masks.open(APRON + y, APRON + z));
                while bits != 0 {
                    let start = bits.trailing_zeros();
                    let len = (!(bits >> start)).trailing_zeros();
                    let run = (u64::MAX >> (64 - len)) << start;
                    runs.push(run);
                    bits &= !run;
                }
            }
        }
        starts.push(runs.len() as u32);
        // Join each run to the runs it overlaps below and behind.
        let mut parent: Vec<u32> = (0..runs.len() as u32).collect();
        let row_runs = |row: usize| starts[row] as usize..starts[row + 1] as usize;
        for z in 0..CELLS {
            for y in 0..CELLS {
                let row = y + CELLS * z;
                for i in row_runs(row) {
                    for other in [(y > 0).then(|| row - 1), (z > 0).then(|| row - CELLS)].into_iter().flatten() {
                        for j in row_runs(other) {
                            if runs[i] & runs[j] != 0 {
                                union(&mut parent, i as u32, j as u32);
                            }
                        }
                    }
                }
            }
        }
        // Per region (by its root, the first run): whether it touches a
        // face, then the spaces in order of their first run.
        let mut touches = vec![false; runs.len()];
        for z in 0..CELLS {
            for y in 0..CELLS {
                let edge_row = y == 0 || y == CELLS - 1 || z == 0 || z == CELLS - 1;
                for i in row_runs(y + CELLS * z) {
                    if edge_row || runs[i] & (1 | 1 << (CELLS - 1)) != 0 {
                        let root = find(&mut parent, i as u32) as usize;
                        touches[root] = true;
                    }
                }
            }
        }
        let mut space_of_root = vec![NO_SPACE; runs.len()];
        let mut spaces: Vec<Space> = Vec::new();
        let mut space = vec![NO_SPACE; runs.len()];
        for i in 0..runs.len() {
            let root = find(&mut parent, i as u32) as usize;
            if root == i && touches[i] && spaces.len() < NO_SPACE as usize {
                space_of_root[i] = spaces.len() as u16;
                spaces.push(Space::NONE);
            }
            space[i] = space_of_root[root];
        }
        // Where each space touches the faces (`Face`'s layout, rows along
        // `face_axes`' second axis: x faces a row per z, a bit per y; y
        // faces a row per z, a bit per x; z faces a row per y, a bit per
        // x), and the pieces its cells lie in.
        for z in 0..CELLS {
            for y in 0..CELLS {
                for i in row_runs(y + CELLS * z) {
                    let Some(s) = spaces.get_mut(space[i] as usize) else { continue };
                    let run = runs[i];
                    s.pieces |= row_pieces(run, y, z);
                    if run & 1 != 0 {
                        s.faces[0][z] |= 1 << y;
                    }
                    if run >> (CELLS - 1) & 1 != 0 {
                        s.faces[1][z] |= 1 << y;
                    }
                    if y == 0 {
                        s.faces[2][z] |= run;
                    }
                    if y == CELLS - 1 {
                        s.faces[3][z] |= run;
                    }
                    if z == 0 {
                        s.faces[4][y] |= run;
                    }
                    if z == CELLS - 1 {
                        s.faces[5][y] |= run;
                    }
                }
            }
        }
        Regions { starts: starts.into(), runs: runs.into(), space: space.into(), spaces: Arc::from(spaces) }
    }

    /// The run holding owned cell `c`, if it is open.
    fn run_at(&self, c: UVec3) -> Option<usize> {
        let row = c.y as usize + CELLS * c.z as usize;
        (self.starts[row] as usize..self.starts[row + 1] as usize).find(|&i| self.runs[i] >> c.x & 1 == 1)
    }

    /// The space index of owned cell `cell` (clamped into the node):
    /// [`NO_SPACE`] in a sealed pocket, `None` in rock.
    pub fn space_index_at(&self, cell: UVec3) -> Option<u16> {
        self.run_at(cell.min(UVec3::splat(CELLS as u32 - 1))).map(|i| self.space[i])
    }

    /// The space index at `p` (buffer samples, as a mesh's positions): of
    /// the owned cell holding it, [`NO_SPACE`] in rock, a sealed pocket or
    /// outside the owned cells. For tools that count triangles by space.
    pub fn space_index_of_point(&self, p: bevy_math::Vec3) -> u16 {
        let c = (p - APRON as f32).floor().as_ivec3();
        if c.cmplt(bevy_math::IVec3::ZERO).any() || c.cmpge(bevy_math::IVec3::splat(CELLS as i32)).any() {
            return NO_SPACE;
        }
        self.space_index_at(c.as_uvec3()).unwrap_or(NO_SPACE)
    }

    /// The open space holding owned cell `cell` (clamped into the node):
    /// [`Space::NONE`] for a sealed pocket, `None` in rock (the eye is in
    /// rock: the walk starts from every face).
    pub fn space_at(&self, cell: UVec3) -> Option<Space> {
        self.space_index_at(cell).map(|s| if s == NO_SPACE { Space::NONE } else { self.spaces[s as usize] })
    }

    /// The spaces the chunk's mesh lies in: those of the regions holding
    /// an owned cut cell of the pieces meshed, sorted ([`NO_SPACE`] for
    /// sealed pockets). Every cut cell emits triangles and is open, so these
    /// are the spaces of its triangles, without asking each one.
    pub fn meshed(&self, masks: &Masks, pieces: PieceSet) -> Box<[u16]> {
        let mut seen = vec![false; self.spaces.len() + 1];
        for z in 0..CELLS {
            for y in 0..CELLS {
                let cut = owned(masks.cut(APRON + y, APRON + z)) & row_cells(pieces, y, z);
                if cut == 0 {
                    continue;
                }
                let row = y + CELLS * z;
                for i in self.starts[row] as usize..self.starts[row + 1] as usize {
                    if self.runs[i] & cut != 0 {
                        let s = self.space[i];
                        seen[if s == NO_SPACE { self.spaces.len() } else { s as usize }] = true;
                    }
                }
            }
        }
        let mut out: Vec<u16> = (0..self.spaces.len()).filter(|&s| seen[s]).map(|s| s as u16).collect();
        if seen[self.spaces.len()] {
            out.push(NO_SPACE);
        }
        out.into()
    }
}

/// A node's open spaces by samples instead of cells
/// (`docs/occluder/octant-connectivity.md`, "The same fact for today's spaces"): the
/// 6-connected components of its empty owned samples that touch a face
/// (those touching only one face merged per face). A diagonal seam of solid
/// samples, which open cells straddle, splits them; and so does a cave's mouth
/// (`mouths.rs`).
/// What the culling keeps of a node ([`crate::occlusion::Occlusion::spaces`]).
pub struct SampleSpaces {
    comps: Components,
    /// Per component its space, or [`NO_SPACE`] (touches no face).
    space: Vec<u16>,
    /// The spaces, a face's squares where one of its samples is a corner:
    /// a line crossing the face does so in such a square, so same-level
    /// neighbours' masks meet where it crosses.
    pub spaces: Arc<[Space]>,
    /// The mouths between two of them.
    pub mouths: Vec<Mouth>,
}

impl std::fmt::Debug for SampleSpaces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SampleSpaces({} components, {} spaces)", self.comps.len(), self.spaces.len())
    }
}

impl SampleSpaces {
    pub fn of_masks(masks: &Masks) -> SampleSpaces {
        Self::of_components(mouths::split(masks))
    }

    /// With caves and the air they open to one space, for what knows no mouths
    /// ([`crate::packed`]).
    pub fn unsplit(masks: &Masks) -> SampleSpaces {
        Self::of_components((Components::of_box(masks, UVec3::splat(APRON as u32), CELLS), Vec::new()))
    }

    fn of_components((comps, found): (Components, Vec<mouths::Mouth>)) -> SampleSpaces {
        let n = CELLS;
        let mut mouthed = vec![false; comps.len()];
        for m in &found {
            (mouthed[m.0 as usize], mouthed[m.1 as usize]) = (true, true);
        }
        // A component touching two faces or more is a space of its own.
        // Those touching one face (nine in ten: pockets the surface cuts at
        // the face) lead nowhere, so each face's are one space: reached
        // when any of them is, never passing the walk on. One with a mouth is a
        // space of its own, whatever it touches.
        let mut space = vec![NO_SPACE; comps.len()];
        let mut count = 0usize;
        let mut per_face = [NO_SPACE; 6];
        for (c, f) in comps.faces.iter().enumerate() {
            if count >= NO_SPACE as usize || (*f == 0 && !mouthed[c]) {
                continue;
            }
            if f.count_ones() == 1 && !mouthed[c] {
                let slot = &mut per_face[f.trailing_zeros() as usize];
                if *slot == NO_SPACE {
                    *slot = count as u16;
                    count += 1;
                }
                space[c] = *slot;
            } else {
                space[c] = count as u16;
                count += 1;
            }
        }
        // Per space and face, its samples on the face plane (61 × 61, the
        // faces' layout), then squares.
        let mut planes = vec![[[0u64; CELLS + 1]; 6]; count];
        let mut pieces = vec![0 as PieceSet; count];
        for z in 0..=n {
            for y in 0..=n {
                for (run, c) in comps.row_runs(y, z) {
                    let Some(s) = space.get(c as usize).filter(|&&s| s != NO_SPACE).map(|&s| s as usize) else { continue };
                    let bits = run >> APRON;
                    pieces[s] |= row_pieces(bits & FULL_ROW, y.min(n - 1), z.min(n - 1));
                    let p = &mut planes[s];
                    p[0][z] |= (bits & 1) << y;
                    p[1][z] |= (bits >> n & 1) << y;
                    if y == 0 {
                        p[2][z] |= bits;
                    }
                    if y == n {
                        p[3][z] |= bits;
                    }
                    if z == 0 {
                        p[4][y] |= bits;
                    }
                    if z == n {
                        p[5][y] |= bits;
                    }
                }
            }
        }
        let spaces: Vec<Space> = planes
            .iter()
            .zip(&pieces)
            .map(|(p, &pieces)| {
                let mut out = Space { faces: [[0; CELLS]; 6], pieces };
                for f in 0..6 {
                    for v in 0..n {
                        let m = p[f][v] | p[f][v + 1];
                        out.faces[f][v] = (m | m >> 1) & FULL_ROW;
                    }
                }
                out
            })
            .collect();
        let mouths = found.into_iter().map(|(a, b, lo, hi)| (space[a as usize], space[b as usize], lo, hi)).filter(|m| m.0 != NO_SPACE && m.1 != NO_SPACE).collect();
        SampleSpaces { comps, space, spaces: Arc::from(spaces), mouths }
    }

    /// The spaces of the empty corners of owned cell `cell` (clamped into
    /// the node), merged into one: the eye's space. `None` if no corner is
    /// empty; [`Space::NONE`] if none touches a face.
    pub fn space_at(&self, cell: UVec3) -> Option<Space> {
        let mut out: Option<Space> = None;
        for comp in self.corner_components(cell) {
            let merged = out.get_or_insert(Space::NONE);
            if let Some(s) = self.spaces.get(self.space[comp as usize] as usize) {
                for f in 0..6 {
                    for v in 0..CELLS {
                        merged.faces[f][v] |= s.faces[f][v];
                    }
                }
                merged.pieces |= s.pieces;
            }
        }
        out
    }

    /// The components of the empty corners of owned cell `cell` (clamped into
    /// the node).
    pub(crate) fn corner_components(&self, cell: UVec3) -> impl Iterator<Item = u32> + '_ {
        let c = cell.min(UVec3::splat(CELLS as u32 - 1));
        (0..8u32).filter_map(move |k| self.comps.at(c + UVec3::new(k & 1, k >> 1 & 1, k >> 2)))
    }

    /// The spaces the node's mesh lies in: those of the empty corners of
    /// its owned cut cells in the pieces meshed, sorted ([`NO_SPACE`] for
    /// components touching no face). A cut cell's triangles face its empty
    /// pieces, each holding an empty corner.
    pub fn meshed(&self, masks: &Masks, pieces: PieceSet) -> Box<[u16]> {
        let mut seen = vec![false; self.spaces.len() + 1];
        for z in 0..CELLS {
            for y in 0..CELLS {
                let cut = masks.cut(APRON + y, APRON + z) & (row_cells(pieces, y, z) & FULL_ROW) << APRON;
                if cut == 0 {
                    continue;
                }
                let corners = cut | cut << 1;
                for (dy, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    for (run, c) in self.comps.row_runs(y + dy, z + dz) {
                        if run & corners != 0 {
                            let s = self.space[c as usize];
                            seen[if s == NO_SPACE { self.spaces.len() } else { s as usize }] = true;
                        }
                    }
                }
            }
        }
        let mut out: Vec<u16> = (0..self.spaces.len()).filter(|&s| seen[s]).map(|s| s as u16).collect();
        if seen[self.spaces.len()] {
            out.push(NO_SPACE);
        }
        out.into()
    }
}
