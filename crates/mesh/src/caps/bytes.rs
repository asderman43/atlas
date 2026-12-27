//! An [`Outline`] as bytes, to be kept on disk: its solid rows, then its marks. The size and
//! face are the reader's to know, and how many marks follow is what [`count`] says for the rows,
//! so bytes that are taken make an outline [`Outline::cap`] can't fail on.

use atlas_voxel::{APRON, CHANNELS, ISO};

use super::{lines::{count, each, Line, SIDE}, Mark, Outline, NONE};

impl Outline {
    pub fn to_bytes(&self, out: &mut Vec<u8>) {
        out.extend(self.solid.iter().flat_map(|row| row.to_le_bytes()));
        out.extend(self.marks.iter().flat_map(|m| [m.ends[0], m.ends[1], m.channel, m.light as u8]));
    }

    /// The outline of face `face` of a buffer of `size` samples a side that `bytes` begins with,
    /// which is taken off them; `None` if they are not one.
    pub fn from_bytes(bytes: &mut &[u8], size: usize, face: usize) -> Option<Outline> {
        let n = size.checked_sub(2 * APRON - 1).filter(|n| (2..=SIDE).contains(n))?;
        if face >= 6 {
            return None;
        }
        let (rows, rest) = bytes.split_at_checked(n * 8)?;
        let solid: Box<[u64]> = rows.as_chunks::<8>().0.iter().map(|w| u64::from_le_bytes(*w)).collect();
        if solid.iter().all(|&row| row == 0) || solid.iter().any(|&row| row >> n != 0) {
            return None;
        }
        let mut room = [Line::default(); SIDE];
        let (lines, vertices, _) = count(&solid, &mut room);
        let (marks, rest) = rest.split_at_checked(vertices * 4)?;
        let marks: Box<[Mark]> = marks.as_chunks::<4>().0.iter().map(|&[a, b, channel, light]| Mark { ends: [a, b], channel, light: light as i8 }).collect();
        if marks.iter().any(|m| (m.channel != NONE && m.channel as usize >= CHANNELS) || m.light < 1) {
            return None;
        }
        // A crossing lies between rock and air: else it is nowhere.
        let mut next = marks.iter();
        for line in lines {
            each(line.points).for_each(|_| _ = next.next());
            let crossings = line.along.count_ones() + line.across.count_ones();
            if !next.by_ref().take(crossings as usize).all(|m| (m.ends[0] > ISO) != (m.ends[1] > ISO)) {
                return None;
            }
        }
        *bytes = rest;
        Some(Outline { size, face, solid, marks })
    }
}
