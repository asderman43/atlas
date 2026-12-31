#!/usr/bin/env python3
"""Lets a git worktree build in the main checkout's target/, so Bevy is compiled once and
builds wait for each other (docs/guides/shared-build.md).

Cargo names what it builds of the workspace by the path inside it, so two checkouts in one
folder would take each other's code for their own. Each worktree gets a number, added to
`codegen-units` of the workspace's crates and build scripts: cargo names by that too. The
number and the folder stand in one file, .cargo/tree.toml, which git leaves out: a worktree
without it builds in its own target/, slower and never wrong.

    python3 scripts/shared_build.py            join (again: does nothing)
    python3 scripts/shared_build.py --status   which worktrees share, by which number
    python3 scripts/shared_build.py --off      build in this worktree's own target/ again
"""

import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MINE = ROOT / ".cargo/tree.toml"
# What rustc takes without a number: for crates built incrementally, and for the others.
DEV, RELEASE = 256, 16


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()


def common():
    """The folder of git's that all worktrees share."""
    return (ROOT / git("rev-parse", "--git-common-dir")).resolve()


def holder(slot):
    """The worktree a number belongs to, if it is still there and still uses it."""
    try:
        tree = Path(slot.read_text(encoding="utf-8").strip())
        return tree if told(tree) == (int(slot.name), tree) else None
    except (OSError, ValueError):
        return None


def told(tree):
    """The number and the place in a worktree's file. One moved or copied tells another place."""
    try:
        first = (tree / ".cargo/tree.toml").read_text(encoding="utf-8").splitlines()[0]
        number, place = first.removeprefix("# tree ").split(" ", 1)
        return int(number), Path(place)
    except (OSError, ValueError, IndexError):
        return None


def take(slots):
    """The lowest free number, now this worktree's."""
    slots.mkdir(exist_ok=True)
    lock = slots / "lock"
    for _ in range(100):
        try:
            os.close(os.open(lock, os.O_CREAT | os.O_EXCL))
            break
        except FileExistsError:
            # (Left by one that was killed.)
            if time.time() - lock.stat().st_mtime > 30:
                lock.unlink(missing_ok=True)
            time.sleep(0.1)
    else:
        sys.exit(f"shared build: {lock} stays locked")
    try:
        number = 1
        while (slots / str(number)).exists() and holder(slots / str(number)):
            number += 1
        write(number)
        (slots / str(number)).write_text(str(ROOT), encoding="utf-8")
        return number
    finally:
        lock.unlink(missing_ok=True)


def write(number):
    shared = (common().parent / "target").as_posix()
    text = f"""# tree {number} {ROOT}
# Written by scripts/shared_build.py. Not to be copied to another worktree.
[build]
build-dir = "{shared}"
"""
    for profile, units in (("dev", DEV), ("release", RELEASE)):
        text += f"\n[profile.{profile}]\ncodegen-units = {units + number}\n"
        text += f"\n[profile.{profile}.build-override]\ncodegen-units = {units + number}\n"
    MINE.parent.mkdir(exist_ok=True)
    part = MINE.with_suffix(".part")
    part.write_text(text, encoding="utf-8")
    part.replace(MINE)


def same_libraries(main):
    """Whether third_party/ is the main checkout's: it is built once for all. If so its files
    take the dates there, or cargo builds them, and half of Bevy after them, again."""
    def files(root):
        return {f.relative_to(root): f for f in (root / "third_party").rglob("*") if f.is_file()}
    here, there = files(ROOT), files(main)
    if here.keys() != there.keys() or any(here[f].read_bytes() != there[f].read_bytes() for f in here):
        return False
    for f in here:
        date = there[f].stat().st_mtime_ns
        os.utime(here[f], ns=(date, date))
    return True


def join():
    main = common().parent
    if main == ROOT:
        return "the main checkout: its target/ is the one the worktrees share"
    if "codegen-units" not in (main / "Cargo.toml").read_text(encoding="utf-8"):
        return "not shared: the main checkout's branch doesn't have shared builds yet"
    if (main / "bench/.trees") in ROOT.parents:
        return "not shared: scripts/perf.py builds this one in bench/.target"
    known = told(ROOT)
    slots = common() / "atlas-trees"
    if known and known[1] == ROOT and holder(slots / str(known[0])) == ROOT:
        return f"shared already, as number {known[0]}"
    if not same_libraries(main):
        MINE.unlink(missing_ok=True)
        return "not shared: third_party/ differs from the main checkout's"
    number = take(slots)
    # A number used before has left builds behind: sources older than those look built.
    for f in git("ls-files", "-z", "*.rs", "*.toml", "*.wesl").split("\0"):
        if f and not f.startswith("third_party/") and (ROOT / f).exists():
            os.utime(ROOT / f)
    return f"shared, as number {number}: builds go to {main / 'target'}"


def main():
    parser = argparse.ArgumentParser(description="Lets a worktree build in the main checkout's target/.")
    which = parser.add_mutually_exclusive_group()
    which.add_argument("--status", action="store_true", help="which worktrees share, by which number")
    which.add_argument("--off", action="store_true", help="build in this worktree's own target/ again")
    args = parser.parse_args()
    if args.off:
        MINE.unlink(missing_ok=True)
        print("not shared: this worktree builds in its own target/")
    elif args.status:
        slots = common() / "atlas-trees"
        for slot in sorted((s for s in slots.glob("*") if s.name.isdigit()), key=lambda s: int(s.name)):
            print(slot.name, holder(slot) or "free")
    else:
        print("shared build:", join())


if __name__ == "__main__":
    main()
