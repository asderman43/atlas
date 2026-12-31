//! A hash of source files, so that what was saved is made anew when what makes it changes.
//! Run by the game's `build.rs`, which takes this file in as it is: std only.

use std::path::Path;

/// Of the files at and under `paths` (relative to `root`): their names and contents, carriage
/// returns left out, so a checkout with other line ends hashes the same.
pub fn hash(root: &Path, paths: &[&str]) -> std::io::Result<u64> {
    let mut files = Vec::new();
    for path in paths {
        walk(root, path, &mut files)?;
    }
    files.sort();
    let mut h = 0xcbf2_9ce4_8422_2325;
    for file in files {
        let content = std::fs::read(root.join(&file))?;
        let content = content.into_iter().filter(|&b| b != b'\r');
        // Zeros between, which no name holds: a name and a content don't run together.
        for b in file.bytes().chain([0]).chain(content).chain([0]) {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(h)
}

/// The files at and under `path`, named with `/` on every system.
fn walk(root: &Path, path: &str, out: &mut Vec<String>) -> std::io::Result<()> {
    if !root.join(path).is_dir() {
        out.push(path.to_string());
        return Ok(());
    }
    for entry in std::fs::read_dir(root.join(path))? {
        walk(root, &format!("{path}/{}", entry?.file_name().to_string_lossy()), out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_changes_with_a_source_file_and_not_with_its_line_ends() {
        let root = std::env::temp_dir().join(format!("atlas-far-hash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        let put = |name: &str, content: &str| std::fs::write(root.join(name), content).unwrap();
        let of = || hash(&root, &["src", "toolchain"]).unwrap();
        put("toolchain", "1");
        put("src/a.rs", "one\ntwo\n");
        put("src/deep/b.rs", "three");
        let first = of();
        put("src/a.rs", "one\r\ntwo\r\n");
        assert_eq!(of(), first, "line ends");
        for (name, content) in [("src/deep/b.rs", "four"), ("src/c.rs", ""), ("toolchain", "2")] {
            let before = of();
            put(name, content);
            assert_ne!(of(), before, "{name}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
