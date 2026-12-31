use std::io::{Read, Write};

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

use atlas_voxel::Sample;

use super::VOLUME;

/// Compresses a chunk's samples.
pub fn encode(samples: &[Sample]) -> Vec<u8> {
    encode_edited(samples, None)
}

/// Compresses a chunk's samples, and which are edits if it holds any.
pub fn encode_edited(samples: &[Sample], edited: Option<&[bool]>) -> Vec<u8> {
    let mut planes = Vec::with_capacity(samples.len() * 3);
    planes.extend(samples.iter().map(|s| s.0 as u8));
    planes.extend(samples.iter().map(|s| (s.0 >> 8) as u8));
    if let Some(mask) = edited {
        planes.extend(mask.iter().map(|&e| e as u8));
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(&planes).expect("writing to memory");
    z.finish().expect("writing to memory")
}

pub fn decode(bytes: &[u8]) -> Result<Vec<Sample>, String> {
    Ok(decode_edited(bytes)?.0)
}

/// A chunk's samples, and which are edits if it holds any.
pub fn decode_edited(bytes: &[u8]) -> Result<(Vec<Sample>, Option<Vec<bool>>), String> {
    let mut planes = Vec::with_capacity(VOLUME * 3);
    ZlibDecoder::new(bytes).read_to_end(&mut planes).map_err(|e| format!("chunk data: {e}"))?;
    if planes.len() != VOLUME * 2 && planes.len() != VOLUME * 3 {
        return Err(format!("chunk data: {} bytes, expected {} or {}", planes.len(), VOLUME * 2, VOLUME * 3));
    }
    let samples = (0..VOLUME).map(|i| Sample(planes[i] as u16 | (planes[VOLUME + i] as u16) << 8)).collect();
    let mask = (planes.len() == VOLUME * 3).then(|| planes[VOLUME * 2..].iter().map(|&e| e != 0).collect());
    Ok((samples, mask))
}

/// A saved chunk as written: compressed, and whether it holds edits.
#[derive(Clone, Debug, PartialEq)]
pub struct Blob {
    pub bytes: Vec<u8>,
    pub edited: bool,
}
