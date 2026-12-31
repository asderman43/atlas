//! The folder of far chunks: `<far>/<key>/<level>/<x>.<y>.<z>.bin`, a magic, the chunk zlib
//! compressed, and a checksum over both. Written beside and renamed, so nobody reads half a file;
//! a file that is missing, cut off, damaged or not ours reads as nothing, and is written over.
//! Nothing here runs on the frame's threads.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    time::Duration,
};

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

use super::{codec, FarChunk};
use crate::lod::NodeKey;

/// Raised when the files are laid out or read another way.
const VERSION: u32 = 1;
const MAGIC: &[u8; 8] = b"atlasfar";
/// Bytes of files kept: past it nothing more is written.
const LIMIT: u64 = 2 << 30;
/// No chunk is near this: more is not one.
const LARGEST: u64 = 64 << 20;

pub struct FarCache {
    /// The folder of all keys, and this key's in it.
    far: PathBuf,
    own: PathBuf,
    /// Bytes of this key's files, as far as counted.
    held: AtomicU64,
    limit: u64,
    /// Each said once.
    full: AtomicBool,
    failed: AtomicBool,
}

impl FarCache {
    /// In folder `far`, of the chunks of `seed` as the sources of hash `sources` make them.
    pub fn new(far: PathBuf, seed: u32, sources: &str) -> FarCache {
        let own = far.join(format!("{seed}-{VERSION}-{sources}"));
        FarCache { far, own, held: AtomicU64::new(0), limit: LIMIT, full: AtomicBool::new(false), failed: AtomicBool::new(false) }
    }

    pub fn path(&self, key: NodeKey) -> PathBuf {
        let [x, y, z] = key.index.to_array();
        self.own.join(format!("{}/{x}.{y}.{z}.bin", key.level))
    }

    pub fn read(&self, key: NodeKey) -> Option<FarChunk> {
        let mut bytes = Vec::new();
        std::fs::File::open(self.path(key)).ok()?.take(LARGEST).read_to_end(&mut bytes).ok()?;
        codec::decode(key, &open(&bytes)?)
    }

    /// `chunk` as [`write`](Self::write) takes it: quick, for the thread that has the chunk.
    pub fn encode(key: NodeKey, chunk: &FarChunk) -> Vec<u8> {
        codec::encode(key, chunk)
    }

    /// Compresses and writes the file of `key`. A line to log, if one is due.
    pub fn write(&self, key: NodeKey, encoded: &[u8]) -> Option<String> {
        let failed = |e: std::io::Error| (!self.failed.swap(true, Relaxed)).then(|| format!("far chunks are not all saved: {}: {e}", self.own.display()));
        let bytes = match seal(encoded) {
            Ok(bytes) => bytes,
            Err(e) => return failed(e),
        };
        let size = bytes.len() as u64;
        if self.held.load(Relaxed) + size > self.limit {
            return (!self.full.swap(true, Relaxed)).then(|| format!("{} holds {} MB: no more far chunks are saved", self.own.display(), self.limit >> 20));
        }
        match write_beside(&self.path(key), &bytes) {
            Ok(()) => {
                self.held.fetch_add(size, Relaxed);
                None
            }
            Err(e) => failed(e),
        }
    }

    /// Removes every key's folder in `far`, and `far` if nothing else is in it.
    pub fn remove_all(far: &Path) {
        remove_keys(far, None);
        let _ = std::fs::remove_dir(far);
    }

    /// At the start: removes the folders of other keys and what writes were cut off at a day ago,
    /// and counts what is held.
    pub fn tidy(&self) {
        remove_keys(&self.far, Some(&self.own));
        for entry in entries(&self.own).flat_map(|level| entries(&level.path())) {
            let Ok(about) = entry.metadata() else { continue };
            let unfinished = entry.path().extension().is_some_and(|e| e == "tmp");
            // A day old: another game may be writing a younger one.
            let old = about.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > Duration::from_secs(24 * 3600));
            if unfinished && old {
                let _ = std::fs::remove_file(entry.path());
            } else {
                self.held.fetch_add(about.len(), Relaxed);
            }
        }
    }
}

fn remove_keys(far: &Path, but: Option<&Path>) {
    for entry in entries(far) {
        let kept = but.is_some_and(|b| b == entry.path());
        if !kept && is_key(&entry.file_name().to_string_lossy()) && entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn entries(dir: &Path) -> impl Iterator<Item = std::fs::DirEntry> {
    std::fs::read_dir(dir).into_iter().flatten().flatten()
}

/// Whether a folder's name is a key's: `seed-version-hash`.
fn is_key(name: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut parts = name.split('-');
    let [seed, version, hash, more] = std::array::from_fn(|_| parts.next());
    seed.is_some_and(number) && version.is_some_and(number) && hash.is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit())) && more.is_none()
}

/// Tells damaged bytes from those written: as FNV-1a, but eight bytes at a time.
fn checksum(bytes: &[u8]) -> [u8; 8] {
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
    let (words, rest) = bytes.as_chunks::<8>();
    let h = words.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| mix(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, b| mix(h, *b as u64)).to_le_bytes()
}

/// A file's bytes.
fn seal(content: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut zlib = ZlibEncoder::new(MAGIC.to_vec(), Compression::fast());
    zlib.write_all(content)?;
    let mut bytes = zlib.finish()?;
    let sum = checksum(&bytes);
    bytes.extend(sum);
    Ok(bytes)
}

/// What [`seal`] was given, if the bytes are as it made them.
fn open(bytes: &[u8]) -> Option<Vec<u8>> {
    let (sealed, sum) = bytes.split_last_chunk::<8>()?;
    let zlib = sealed.strip_prefix(MAGIC)?;
    if checksum(sealed) != *sum {
        return None;
    }
    let mut content = Vec::new();
    ZlibDecoder::new(zlib).take(LARGEST).read_to_end(&mut content).ok()?;
    Some(content)
}

fn write_beside(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // Two games may write at once, and two tasks of one.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let beside = path.with_extension(format!("{}-{}.tmp", std::process::id(), WRITES.fetch_add(1, Relaxed)));
    std::fs::write(&beside, bytes).and_then(|()| std::fs::rename(&beside, path)).inspect_err(|_| _ = std::fs::remove_file(&beside))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_math::IVec3;

    const KEY: NodeKey = NodeKey { level: 4, index: IVec3::new(-2, 0, 3) };

    fn cache(name: &str) -> FarCache {
        let dir = std::env::temp_dir().join(format!("atlas-far-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        FarCache::new(dir, 7, "0123456789abcdef")
    }

    fn put(cache: &FarCache, chunk: &FarChunk) -> Option<String> {
        cache.write(KEY, &FarCache::encode(KEY, chunk))
    }

    #[test]
    fn a_cut_off_or_damaged_file_is_refused() {
        let cache = cache("damaged");
        let chunk = FarChunk::Surface(Box::new(crate::far::tests::small()));
        assert_eq!(put(&cache, &chunk), None);
        assert_eq!(cache.read(KEY), Some(chunk));
        let whole = std::fs::read(cache.path(KEY)).unwrap();
        for length in 0..whole.len() {
            std::fs::write(cache.path(KEY), &whole[..length]).unwrap();
            assert_eq!(cache.read(KEY), None, "cut to {length} of {}", whole.len());
        }
        for at in 0..whole.len() {
            let mut damaged = whole.clone();
            damaged[at] ^= 4;
            std::fs::write(cache.path(KEY), damaged).unwrap();
            assert_eq!(cache.read(KEY), None, "byte {at}");
        }
        std::fs::remove_dir_all(&cache.far).unwrap();
    }

    #[test]
    fn past_the_limit_nothing_is_written_and_it_is_said_once() {
        let mut cache = cache("full");
        cache.limit = 1;
        assert!(put(&cache, &FarChunk::Air).is_some());
        assert_eq!(put(&cache, &FarChunk::Air), None);
        assert!(!cache.path(KEY).exists());
    }

    #[test]
    fn a_failed_write_is_said_once() {
        let cache = cache("failing");
        std::fs::write(&cache.far, "a file where the folder goes").unwrap();
        assert!(put(&cache, &FarChunk::Air).is_some());
        assert_eq!(put(&cache, &FarChunk::Air), None);
        std::fs::remove_file(&cache.far).unwrap();
    }

    #[test]
    fn only_other_keys_folders_and_old_unfinished_files_go() {
        let cache = cache("tidy");
        assert_eq!(put(&cache, &FarChunk::Rock), None);
        let size = std::fs::metadata(cache.path(KEY)).unwrap().len();
        let others = ["7-1-00000000000000aa", "8-1-0123456789abcdef", "mine", "7-1-short"];
        for name in others {
            std::fs::create_dir_all(cache.far.join(name)).unwrap();
        }
        let level = cache.path(KEY).parent().unwrap().to_path_buf();
        for (name, hours) in [("old.1-1.tmp", 25), ("new.1-2.tmp", 0)] {
            let file = std::fs::File::create(level.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
        }
        let again = FarCache::new(cache.far.clone(), 7, "0123456789abcdef");
        again.tidy();
        let left: Vec<bool> = others.iter().map(|n| cache.far.join(n).exists()).collect();
        assert_eq!(left, [false, false, true, true], "{others:?}");
        assert!(!level.join("old.1-1.tmp").exists() && level.join("new.1-2.tmp").exists());
        assert_eq!(again.read(KEY), Some(FarChunk::Rock));
        assert_eq!(again.held.load(Relaxed), size);
        FarCache::remove_all(&cache.far);
        assert!(!cache.own.exists() && cache.far.join("mine").exists());
        std::fs::remove_dir_all(&cache.far).unwrap();
    }
}
