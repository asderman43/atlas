//! Writing a world, on the save's thread: the chunks, then the file beside them, then what the
//! folder says of itself.
//!
//! A world of the old resolution (`regions/before.rs`) can't be written back as it was, so first
//! its chunks, its state file and `world.yaml` are copied to `before-half/` in its folder
//! (`<name>.before-half/` beside a `--save` file), `before-half-2/` and on if that is taken by another
//! world; a copy of this very one, from a save that failed after it, will do. A copy
//! is made as `old.rs` makes one: under another name, forced to disk, compared, then renamed. If it
//! fails, nothing is saved.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use bevy::{math::IVec3, prelude::{info, warn}};

use atlas_world::{regions::{rename_new, Blob}, save::SaveGame};

use super::{files::{with_suffix, WorldFiles}, old};

/// Writes the save to `files`; with `wipe`, `chunks` are the whole world.
pub(super) fn write_world(files: &WorldFiles, save: &SaveGame, chunks: Vec<(IVec3, Arc<Blob>)>, wipe: bool) -> Result<(), String> {
    if let Some(copy) = keep_before_half(files).map_err(|e| format!("the world of the old resolution could not be copied, so nothing was saved: {e}"))? {
        info!("{} was of the old resolution: it is kept as it was in {}", files.path().display(), copy.display());
    }
    files.chunks().write(chunks, wipe)?;
    save.write(&files.state())?;
    // The world is saved by now, whatever becomes of what it says of itself.
    if let Err(e) = files.describe(save.seed, &crate::dev::record::utc(std::time::SystemTime::now(), " ", ":")) {
        warn!("{e}");
    }
    Ok(())
}

/// Copies a world whose region files are of the old resolution. Where to.
fn keep_before_half(files: &WorldFiles) -> Result<Option<PathBuf>, String> {
    if !files.chunks().holds_before_half()? {
        return Ok(None);
    }
    let first = match files {
        WorldFiles::Folder(dir) => dir.join("before-half"),
        WorldFiles::Beside(file) => file.with_extension("before-half"),
    };
    let mut names = (1..).map(|n| if n == 1 { first.clone() } else { with_suffix(&first, &format!("-{n}")) });
    let to = loop {
        let to = names.next().expect("a free name");
        if !to.exists() {
            break to;
        }
        if is_copy(files, &to)? {
            return Ok(Some(to));
        }
    };
    old::clear_cut_off(&to);
    let half = with_suffix(&to, &format!(".copying-{}", std::process::id()));
    let copied = copy_through(files, &half, &to);
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&half);
    }
    copied.map(|()| Some(to))
}

/// Copies to `half`, which then gets the name `to`.
fn copy_through(files: &WorldFiles, half: &Path, to: &Path) -> Result<(), String> {
    let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if half.exists() {
        std::fs::remove_dir_all(half).map_err(|e| at(half, e))?;
    }
    let copy = laid_out(files, half)?;
    let chunks = copy.chunks().dir;
    std::fs::create_dir_all(&chunks).map_err(|e| at(&chunks, e))?;
    old::copy_regions(&files.chunks().dir, &chunks)?;
    for (from, to) in beside(files, &copy) {
        // Not every world has both.
        if from.try_exists().map_err(|e| at(&from, e))? {
            old::copy_file(&from, &to)?;
        }
    }
    rename_new(half, to)
}

/// The world's files in a copy at `dir`: laid out as it is, so that it can be loaded as one.
fn laid_out(files: &WorldFiles, dir: &Path) -> Result<WorldFiles, String> {
    Ok(match files {
        WorldFiles::Folder(_) => WorldFiles::Folder(dir.to_path_buf()),
        WorldFiles::Beside(file) => WorldFiles::Beside(dir.join(file.file_name().ok_or_else(|| format!("{}: not a file", file.display()))?)),
    })
}

/// What is copied besides the chunks: from where, to where.
fn beside(files: &WorldFiles, copy: &WorldFiles) -> Vec<(PathBuf, PathBuf)> {
    let mut out = vec![(files.state(), copy.state())];
    if let (WorldFiles::Folder(dir), WorldFiles::Folder(to)) = (files, copy) {
        out.push((dir.join("world.yaml"), to.join("world.yaml")));
    }
    out
}

/// Whether the folder `dir` holds just what the world does now.
fn is_copy(files: &WorldFiles, dir: &Path) -> Result<bool, String> {
    let copy = laid_out(files, dir)?;
    let regions = |dir: &Path| -> Vec<PathBuf> {
        let mut names: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| PathBuf::from(e.file_name())).filter(|n| n.extension().is_some_and(|e| e == "bvr")).collect();
        names.sort();
        names
    };
    let (ours, theirs) = (files.chunks().dir, copy.chunks().dir);
    let names = regions(&ours);
    if names != regions(&theirs) {
        return Ok(false);
    }
    let pairs = names.iter().map(|n| (ours.join(n), theirs.join(n))).chain(beside(files, &copy));
    for (a, b) in pairs {
        if a.exists() != b.exists() {
            return Ok(false);
        }
        let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        if a.exists() && read(&a)? != read(&b)? {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
