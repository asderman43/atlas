//! Filling the dense window: all of it, or, when it moves, what it didn't hold before.

use super::*;

/// Columns of the window, `min..max` in its x and z.
#[derive(Clone, Copy)]
struct Patch {
    min: UVec2,
    max: UVec2,
}

impl WorldGen {
    /// Fills the dense window `terrain` with the world, at level 0's step from its
    /// origin, on every core.
    pub fn generate(&self, terrain: &mut Terrain) {
        self.generate_on(terrain, std::thread::available_parallelism().map_or(4, |n| n.get()).min(16));
    }

    /// [`generate`](Self::generate) on `threads` threads of its own. While
    /// playing, a window move uses a few: on every core it crowded out the
    /// frame's threads, a frame over 16 ms at every move
    /// (`docs/research/frame-pacing.md`).
    pub fn generate_on(&self, terrain: &mut Terrain, threads: usize) {
        let [nx, _, nz] = terrain.dims();
        self.patches(terrain, &[Patch { min: UVec2::ZERO, max: UVec2::new(nx as u32, nz as u32) }], threads);
    }

    /// [`Self::generate_on`] of a window that moved from where `old` is: the samples both hold
    /// are copied, edits and all, and only the others made. `old` is of the same world.
    pub fn generate_moved(&self, terrain: &mut Terrain, old: &Terrain, threads: usize) {
        let dims = terrain.dims();
        let [nx, ny, nz] = dims;
        // In samples.
        let by = (terrain.origin() - old.origin()) / VOXEL;
        // Both windows' part in x and z, in the new one's place.
        let (min, max) = ((-by.xz()).max(IVec2::ZERO), (IVec2::new(nx as i32, nz as i32) - by.xz()).min(IVec2::new(nx as i32, nz as i32)));
        if by.y != 0 || old.dims() != dims || min.cmpge(max).any() {
            return self.generate_on(terrain, threads);
        }
        let all = UVec2::new(nx as u32, nz as u32);
        let (min, max) = (min.as_uvec2(), max.as_uvec2());
        for z in min.y..max.y {
            for y in 0..ny {
                let to = terrain.index(min.x as usize, y, z as usize);
                let from = old.index((min.x as i32 + by.x) as usize, y, (z as i32 + by.z) as usize);
                let n = (max.x - min.x) as usize;
                terrain.samples_mut()[to..to + n].copy_from_slice(&old.samples()[from..from + n]);
            }
        }
        // Before it and after it in z, and beside it in x.
        let patches = [
            Patch { min: UVec2::ZERO, max: UVec2::new(all.x, min.y) },
            Patch { min: UVec2::new(0, max.y), max: all },
            Patch { min: UVec2::new(0, min.y), max: UVec2::new(min.x, max.y) },
            Patch { min: UVec2::new(max.x, min.y), max: UVec2::new(all.x, max.y) },
        ];
        self.patches(terrain, &patches, threads);
    }

    /// Makes patches of the window, each in slabs along z, one a thread: columns are a pure
    /// function of position, so the slabs needn't know about each other.
    fn patches(&self, terrain: &mut Terrain, patches: &[Patch], threads: usize) {
        let [_, ny, _] = terrain.dims();
        let o = terrain.origin();
        for patch in patches.iter().filter(|p| p.min.cmplt(p.max).all()) {
            let (wide, long) = ((patch.max.x - patch.min.x) as usize, (patch.max.y - patch.min.y) as usize);
            let slab = long.div_ceil(threads.max(1));
            let made: Vec<(usize, Vec<Sample>)> = std::thread::scope(|scope| {
                let slabs: Vec<_> = (patch.min.y as usize..patch.max.y as usize)
                    .step_by(slab)
                    .map(|z| {
                        let deep = slab.min(patch.max.y as usize - z);
                        scope.spawn(move || {
                            let columns = self.columns(o.xz() + IVec2::new(patch.min.x as i32, z as i32) * VOXEL, VOXEL, [wide, deep]);
                            (z, self.fill(&columns, o.y, ny))
                        })
                    })
                    .collect();
                slabs.into_iter().map(|s| s.join().expect("a slab of the window")).collect()
            });
            for (z0, samples) in made {
                for (i, row) in samples.chunks_exact(wide).enumerate() {
                    let to = terrain.index(patch.min.x as usize, i % ny, z0 + i / ny);
                    terrain.samples_mut()[to..to + wide].copy_from_slice(row);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_window_is_as_one_made_whole() {
        let gen = WorldGen::default();
        let chunks = UVec3::new(2, 1, 2);
        let mut old = Terrain::new_at(chunks, IVec3::new(5, 0, 4));
        gen.generate(&mut old);
        for to in [IVec3::new(6, 0, 4), IVec3::new(4, 0, 5), IVec3::new(5, 0, 3), IVec3::new(5, 1, 4), IVec3::new(9, 0, 4)] {
            let (mut whole, mut moved) = (Terrain::new_at(chunks, to), Terrain::new_at(chunks, to));
            gen.generate(&mut whole);
            gen.generate_moved(&mut moved, &old, 3);
            assert!(whole.samples() == moved.samples(), "moved to {to}");
        }
    }
}
