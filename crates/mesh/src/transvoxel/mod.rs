//! Transvoxel transition cells (Lengyel 2010): close the seam between a
//! node and a neighbour one level finer across a face, with real geometry
//! that follows the fine side's contour.
//!
//! The coarse node builds them: a strip of transition cells a fraction of
//! a cell deep along the face, its regular cells' border vertices moved in
//! by that much while the finer neighbour is shown. Each cell reads the 9
//! fine samples of its face and triangulates from Lengyel's table
//! ([`tables`], used as published); [`cell`] translates his numbering.
//! The regular cells stay flying edges' own.

pub mod cell;
mod tables;

#[cfg(test)]
mod tests;
