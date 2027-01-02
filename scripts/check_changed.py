#!/usr/bin/env python3
"""Runs the checks that what you changed calls for, and no others.

- a change in `crates/x`: the tests of that crate and of every crate over it, then
  `cargo check` of the whole workspace, the game included;
- a change in the game, an example or `third_party/`: `cargo check` of the workspace;
- a change to the workspace itself (Cargo.toml, Cargo.lock): all of that;
- a change in `tools/`: the Python tools' tests, by uv;
- a change in `scripts/`: the scripts' tests;
- any change: `scripts/check_docs.py`.

It doesn't run the game's own tests, which link Bevy: CI and `cargo test --workspace` do.
Exits 1 if a check fails.

    python3 scripts/check_changed.py               uncommitted changes, new files too
    python3 scripts/check_changed.py --staged      what is about to be committed (the hook)
    python3 scripts/check_changed.py --base dev    everything since this branch left dev
    ... --list                                     say what would run, run nothing
"""

import argparse
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GAME = "atlas"
# At the root: a change here can change how every crate builds.
WORKSPACE = {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml"}
GAME_DIRS = ("src/", "examples/", "third_party/")


def git(*args):
    out = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, check=True).stdout
    return {name for name in out.decode("utf-8").split("\0") if name}


def changed(args):
    # --no-renames: a moved file counts at its old place as well.
    diff = ("diff", "--name-only", "--no-renames", "-z")
    if args.staged:
        return git(*diff, "--cached")
    new = git("ls-files", "--others", "--exclude-standard", "-z")
    if args.base:
        fork = subprocess.run(["git", "merge-base", args.base, "HEAD"], cwd=ROOT,
                              capture_output=True, text=True, check=True).stdout.strip()
        return git(*diff, fork) | new
    return git(*diff, "HEAD") | new


def crates():
    """Each workspace crate: its folder, and the workspace crates it uses."""
    out = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"],
                         cwd=ROOT, capture_output=True, check=True).stdout
    found = {}
    for package in json.loads(out)["packages"]:
        folder = Path(package["manifest_path"]).parent.resolve().relative_to(ROOT).as_posix()
        found[package["name"]] = (folder, {d["name"] for d in package["dependencies"] if d.get("path")})
    return found


def plan(files):
    """The commands for these files, in the order to run them."""
    if not files:
        return []
    commands = [[sys.executable, "scripts/check_docs.py"]]  # the quickest first
    if any(f.startswith("scripts/") for f in files):
        commands.append([sys.executable, "-m", "unittest", "discover", "-s", "scripts/tests"])
    if any(f.startswith("tools/") for f in files):
        commands.append(["uv", "run", "--project", "tools", "python", "-m", "unittest", "discover", "-s", "tools"])
    rust = any(f in WORKSPACE or f.startswith(("crates/", *GAME_DIRS)) for f in files)
    if rust:
        known = crates()
        if files & WORKSPACE:
            hit = set(known)
        else:
            hit = {name for name, (folder, _) in known.items()
                   if folder != "." and any(f.startswith(folder + "/") for f in files)}
        # And every crate over those, until no more join.
        while True:
            over = {name for name, (_, uses) in known.items() if uses & hit} - hit
            if not over:
                break
            hit |= over
        tested = sorted(hit - {GAME})
        if tested:
            commands.append(["cargo", "test", "--quiet", *(a for name in tested for a in ("-p", name))])
        commands.append(["cargo", "check", "--quiet", "--workspace", "--all-targets"])
    return commands


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="Runs the checks that what you changed calls for.")
    which = parser.add_mutually_exclusive_group()
    which.add_argument("--staged", action="store_true", help="what is about to be committed")
    which.add_argument("--base", metavar="BRANCH", help="everything since this branch left BRANCH")
    parser.add_argument("--list", action="store_true", help="say what would run, run nothing")
    args = parser.parse_args()

    files = changed(args)
    commands = plan(files)
    if not commands:
        print("nothing changed, nothing to check")
        return 0
    for command in commands:
        shown = " ".join(["python", *command[1:]] if command[0] == sys.executable else command)
        if args.list:
            print(shown)
            continue
        if not shutil.which(command[0]):
            print(f"FAILED: {command[0]} is not installed: {shown}")
            return 1
        start = time.monotonic()
        run = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        took = f"{time.monotonic() - start:.0f} s"
        if run.returncode:
            print(run.stdout.decode("utf-8", "replace"))
            print(f"FAILED ({took}): {shown}")
            return 1
        print(f"ok ({took}): {shown}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
