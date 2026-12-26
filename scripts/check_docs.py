#!/usr/bin/env python3
"""Checks that the docs hold together (docs/README.md):

- every `docs/...` path named in code, scripts or docs exists, and every
  relative Markdown link leads somewhere;
- every doc has front matter with a known status and a date, and is listed in
  docs/README.md;
- source paths named in docs/memory, docs/guides and CLAUDE.md exist.

Exits 1 if any of that fails. Also warns, without failing, about docs whose
`code` was committed after their `updated` date: they may be out of date.

    python3 scripts/check_docs.py
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STATUSES = {"current", "in rework", "proposed", "agreed", "open", "built", "done", "superseded"}
TEXT = {".rs", ".wesl", ".py", ".sh", ".toml", ".md", ".yml", ".json"}

# Left as they are until the culling rewrite lands (docs/README.md): no front
# matter asked of them. Take this out when they are sorted.
UNSORTED = {"docs/culling.md", "docs/visibility.md", "docs/cave-mouths.md"}
UNSORTED_DIRS = ("docs/occluder/",)

# Lines the rewrite changes too: they keep the old path of a moved doc, so that it
# merges cleanly. A warning, not an error. Fix the paths, then take this out as well.
WAITING = {
    "README.md": {"docs/perf-tooling.md"},
    "crates/visibility/src/shadows.rs": {"docs/octant-walk.md"},
    "crates/visibility/src/zones.rs": {"docs/octant-walk.md"},
    "crates/world/src/generator.rs": {"docs/cave-lod.md"},
    "docs/culling.md": {"docs/caves-and-mountains.md", "docs/cave-lod.md"},
}

DOC_PATH = re.compile(r"(?<![\w/.-])docs/[\w./<>*{},-]*[\w/>*}]")
LINK = re.compile(r"\]\((?!https?:|#|mailto:)([^)\s#]+)(?:#[^)]*)?\)")
SOURCE_PATH = re.compile(r"`((?:src|crates|assets|scripts|examples|\.claude)/[\w./-]+)`")


def git(*args):
    out = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, check=True).stdout
    return out.decode("utf-8")


def front_matter(text):
    """The `key: value` lines between the first two `---`, or None."""
    m = re.match(r"---\r?\n(.*?)\r?\n---\r?\n", text, re.S)
    if not m:
        return None
    return dict(line.split(": ", 1) for line in m[1].splitlines() if ": " in line)


def line_of(text, at):
    return text.count("\n", 0, at) + 1


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    errors, warnings = [], []
    # Tracked files and new ones, but not ignored ones; deleted ones are gone.
    names = git("ls-files", "-z", "--cached", "--others", "--exclude-standard").split("\0")
    files = sorted({n for n in names if n and Path(n).suffix in TEXT and (ROOT / n).is_file()})
    texts = {n: (ROOT / n).read_text(encoding="utf-8") for n in files}

    for name, text in texts.items():
        # Raw research notes quote other people's paths; this script lists old ones.
        if re.search(r"-notes/", name) or name == "scripts/check_docs.py":
            continue
        for m in DOC_PATH.finditer(text):
            # `docs/plans/<slug>.md` and the like are patterns, not paths.
            if re.search(r"[<*{]", m[0]):
                continue
            # A plan's front matter names its branch, which may be `docs/<slug>`.
            if text[:m.start()].endswith("\nbranch: "):
                continue
            if (ROOT / m[0]).exists():
                continue
            if m[0] in WAITING.get(name, ()):
                warnings.append(f"{name}:{line_of(text, m.start())}: old path until the culling rewrite lands: {m[0]}")
            else:
                errors.append(f"{name}:{line_of(text, m.start())}: no such doc: {m[0]}")
        if name.endswith(".md"):
            for m in LINK.finditer(text):
                if not ((ROOT / name).parent / m[1]).exists():
                    errors.append(f"{name}:{line_of(text, m.start())}: broken link: {m[1]}")
        if name == "CLAUDE.md" or name.startswith(("docs/memory/", "docs/guides/")):
            for m in SOURCE_PATH.finditer(text):
                if not (ROOT / m[1]).exists():
                    errors.append(f"{name}:{line_of(text, m.start())}: no such path: {m[1]}")

    index = texts.get("docs/README.md", "")
    listed = {(ROOT / "docs" / m[1]).resolve() for m in LINK.finditer(index)}
    for name, text in texts.items():
        if not name.startswith("docs/") or not name.endswith(".md") or name == "docs/README.md":
            continue
        if re.search(r"-notes/", name):
            continue  # raw research notes, reached from the note they belong to
        if (ROOT / name).resolve() not in listed:
            errors.append(f"{name}: not listed in docs/README.md")
        if name in UNSORTED or name.startswith(UNSORTED_DIRS):
            continue
        head = front_matter(text)
        if head is None:
            errors.append(f"{name}: no front matter")
            continue
        if head.get("status") not in STATUSES:
            errors.append(f"{name}: unknown status: {head.get('status')}")
        updated = head.get("updated", "")
        if not re.fullmatch(r"\d{4}-\d\d-\d\d", updated):
            errors.append(f"{name}: `updated` is not a date: {updated!r}")
            continue
        code = [c.strip() for c in head.get("code", "").strip("[]").split(",") if c.strip()]
        for path in code:
            if not (ROOT / path).exists():
                errors.append(f"{name}: `code` names a missing path: {path}")
        if code:
            changed = git("log", "-1", "--format=%cs", "--", *code).strip()
            if changed > updated:
                warnings.append(f"{name}: its code changed on {changed}, after {updated}")

    for w in warnings:
        print(f"warning: {w}")
    for e in errors:
        print(f"error: {e}")
    print(f"{len(files)} files checked: {len(errors)} errors, {len(warnings)} warnings")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
