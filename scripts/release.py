#!/usr/bin/env python3
"""Makes the next release: a commit for `master` holding only what the game needs.

`master` never takes a merge of `dev`, which would bring the docs and tools along. Its
next commit is `dev`'s files, less everything `ships` doesn't name, on top of the last
release. Your checkout and its uncommitted work are not touched.

    python3 scripts/release.py            origin/dev into a local branch release/<commit>
    python3 scripts/release.py --check    also `cargo check` of exactly those files
    python3 scripts/release.py --list     only say which files would ship
    ... --from REF                        another commit than origin/dev

Pushes nothing: it prints the commands that do.
"""

import argparse
import io
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FILES = {".gitignore", "Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain.toml"}
# third_party whole: its licences and the note of what was changed must go with it.
FOLDERS = ("assets/", "src/", "third_party/")


def ships(path):
    """Whether a file goes into a release. New top-level things don't, until named here."""
    if path in FILES or path.startswith("third_party/"):
        return True
    if path.endswith(".md"):
        return False
    if path.startswith("crates/"):
        inside = path.split("/", 2)[2]
        return inside in ("Cargo.toml", "build.rs") or inside.startswith("src/")
    return path.startswith(FOLDERS)


def git(*args, index=None, stdin=None):
    env = {**os.environ, "GIT_INDEX_FILE": str(index)} if index else None
    out = subprocess.run(["git", *args], cwd=ROOT, env=env, input=stdin, stdout=subprocess.PIPE, check=True)
    return out.stdout


def text(*args, **kwargs):
    return git(*args, **kwargs).decode("utf-8").strip()


def release_tree(entries):
    """The tree of the entries (`mode type hash<tab>path`) that ship."""
    with tempfile.TemporaryDirectory() as folder:
        index = Path(folder) / "index"
        git("update-index", "-z", "--index-info", index=index, stdin=b"".join(e + b"\0" for e in entries))
        return text("write-tree", index=index)


def check(tree):
    """`cargo check` of the tree alone, in target/release-check, whose build is kept."""
    folder = ROOT / "target" / "release-check"
    source = folder / "source"
    shutil.rmtree(source, ignore_errors=True)
    source.mkdir(parents=True)
    with tarfile.open(fileobj=io.BytesIO(git("archive", tree))) as archive:
        archive.extractall(source, filter="data")
    command = ["cargo", "check", "--locked", "--workspace", "--target-dir", str(folder / "build")]
    return subprocess.run(command, cwd=source).returncode == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--from", dest="source", default="origin/dev")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--list", action="store_true")
    args = parser.parse_args()

    git("fetch", "--quiet", "origin")
    source = text("rev-parse", "--verify", args.source + "^{commit}")
    entries = [e for e in git("ls-tree", "-r", "-z", source).split(b"\0") if e]
    entries = [e for e in entries if ships(e.split(b"\t", 1)[1].decode("utf-8"))]
    if args.list:
        print("\n".join(e.split(b"\t", 1)[1].decode("utf-8") for e in entries))
        return 0

    tree = release_tree(entries)
    if tree == text("rev-parse", "origin/master^{tree}"):
        print("master already holds this")
        return 0
    if args.check and not check(tree):
        print("the release doesn't build: is a file it needs left out by `ships`?", file=sys.stderr)
        return 1
    short = source[:8]
    commit = text("commit-tree", tree, "-p", "origin/master", "-m", f"Release: the game at dev {short}")
    branch = f"release/{short}"
    git("branch", "--force", branch, commit)
    print(f"{branch}: {len(entries)} files. To release it:")
    print(f"  git push -u origin {branch}")
    print(f'  gh pr create --base master --head {branch} --title "Release {short}" --body "The game at dev {source}."')
    return 0


if __name__ == "__main__":
    sys.exit(main())
