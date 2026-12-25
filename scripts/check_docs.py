#!/usr/bin/env python3
"""Checks that the docs hold together (docs/README.md):

- every `docs/...` path named in code, scripts or docs exists, and every
  relative Markdown link leads somewhere;
- every doc has front matter with a known status and a date, and is listed in
  docs/README.md;
- source paths named in docs/memory, docs/guides and CLAUDE.md exist;
- names from the code in docs/memory (`Type::name`, `CamelCase`, `snake_case`) are
  still in the code, comments not counted.

Exits 1 if any of that fails.

A doc with `code` in its front matter also has `verified`: a fingerprint of those files
as they were when someone last compared the doc with them. It is made of their contents,
not a commit or a date, so it outlives squashed branches and says the same on every
machine. When they change, the doc is stale: a warning, and with `--base` an error if
the change was made since then.

    python3 scripts/check_docs.py
    python3 scripts/check_docs.py --base origin/dev       as CI does for a PR
    python3 scripts/check_docs.py --verified docs/memory/mesher.md ...
        after comparing them with the code, not before: writes the fingerprint
"""

import argparse
import datetime
import hashlib
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STATUSES = {"current", "in rework", "proposed", "agreed", "open", "built", "done", "superseded"}
TEXT = {".rs", ".wgsl", ".py", ".sh", ".toml", ".md", ".yml", ".json"}

# Left as they are until the culling rewrite lands (docs/README.md): no front
# matter asked of them. Take this out when they are sorted.
UNSORTED = {"docs/culling.md", "docs/visibility.md", "docs/cave-mouths.md"}
UNSORTED_DIRS = ("docs/occluder/",)

# Names docs/memory may use that no source file has: what we took out on purpose, and
# other people's. Keep it short: a name of ours that is gone belongs out of the doc.
FOREIGN = set()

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


def code_of(head):
    return [c.strip() for c in head.get("code", "").strip("[]").split(",") if c.strip()]


def fingerprint(paths):
    """Of the contents git has staged for these paths: what a commit would hold."""
    listed = git("ls-files", "-s", "-z", "--", *paths).split("\0")
    return hashlib.sha256("\n".join(sorted(listed)).encode("utf-8")).hexdigest()[:12]


def changed_since(base):
    fork = git("merge-base", base, "HEAD").strip()
    return set(git("diff", "--name-only", "--no-renames", "-z", fork).split("\0"))


def under(name, paths):
    return any(name == p or name.startswith(p.rstrip("/") + "/") for p in paths)


def names_in_code(texts):
    """Every word in the sources, their `//` comments left out, and the files' own names."""
    words = set()
    for name, text in texts.items():
        words.update(Path(name).with_suffix("").parts)
        if name.endswith((".rs", ".wgsl")):
            text = re.sub(r"(?m)(^|\s)//.*$", "", text)
        elif not name.endswith((".toml", ".py", ".sh")) or name == "scripts/check_docs.py":
            continue
        words.update(re.findall(r"\w+", text))
    return words


def names_in_doc(text):
    """The names from the code a doc puts in backticks, each with where it is."""
    # Fenced blocks are commands; blank them, so that line numbers stay.
    text = re.sub(r"```.*?```", lambda m: re.sub(r"[^\n]", " ", m[0]), text, flags=re.S)
    for m in re.finditer(r"`([^`\n]+)`", text):
        span = re.sub(r"\(.*", "", m[1])  # a call: only what is called
        if re.search(r"[\s/=-]|\.(md|rs|wgsl|py|sh|png|toml|csv|json)$", span):
            continue
        for word in re.findall(r"[A-Za-z_]\w+", span):
            # `ATLAS_*`, `_ms`: the part of a name that several share.
            if word.startswith("_") or word.endswith("_"):
                continue
            if "::" in span or "_" in word or re.search(r"[a-z][A-Z]", word):
                yield word, m.start()


def write_verified(names):
    """Stamps these docs: they were just compared with their code."""
    for name in names:
        name = Path(name).as_posix()
        text = (ROOT / name).read_text(encoding="utf-8")
        code = code_of(front_matter(text) or {})
        if not code:
            print(f"error: {name}: no `code` in its front matter")
            return 1
        loose = git("diff", "--name-only", "--", *code).split()
        if loose:
            print(f"error: {name}: stage its code first (git add): {', '.join(loose)}")
            return 1
        front, rest = text.split("\n---", 1)
        front = re.sub(r"\nverified: .*", "", front)
        front = re.sub(r"\nupdated: .*", f"\nupdated: {datetime.date.today()}", front)
        (ROOT / name).write_text(f"{front}\nverified: {fingerprint(code)}\n---{rest}", encoding="utf-8", newline="\n")
        print(f"verified: {name}")
    return 0


def line_of(text, at):
    return text.count("\n", 0, at) + 1


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="Checks that the docs hold together.")
    parser.add_argument("--base", metavar="REF", help="stale is an error for docs whose code changed since REF")
    parser.add_argument("--verified", nargs="+", metavar="DOC", help="stamp docs just compared with their code")
    args = parser.parse_args()
    if args.verified:
        return write_verified(args.verified)
    changed = changed_since(args.base) if args.base else set()
    errors, warnings = [], []
    # Tracked files and new ones, but not ignored ones; deleted ones are gone.
    names = git("ls-files", "-z", "--cached", "--others", "--exclude-standard").split("\0")
    files = sorted({n for n in names if n and Path(n).suffix in TEXT and (ROOT / n).is_file()})
    texts = {n: (ROOT / n).read_text(encoding="utf-8") for n in files}
    in_code = names_in_code(texts) | FOREIGN

    for name, text in texts.items():
        # Raw research notes quote other people's paths; this script lists old ones.
        if re.search(r"-notes/", name) or name == "scripts/check_docs.py":
            continue
        for m in DOC_PATH.finditer(text):
            # `docs/plans/<slug>.md` and the like are patterns, not paths.
            if re.search(r"[<*{]", m[0]):
                continue
            if (ROOT / m[0]).exists():
                continue
            errors.append(f"{name}:{line_of(text, m.start())}: no such doc: {m[0]}")
        if name.endswith(".md"):
            for m in LINK.finditer(text):
                if not ((ROOT / name).parent / m[1]).exists():
                    errors.append(f"{name}:{line_of(text, m.start())}: broken link: {m[1]}")
        if name == "CLAUDE.md" or name.startswith(("docs/memory/", "docs/guides/")):
            for m in SOURCE_PATH.finditer(text):
                if not (ROOT / m[1]).exists():
                    errors.append(f"{name}:{line_of(text, m.start())}: no such path: {m[1]}")
        if name.startswith("docs/memory/"):
            for word, at in names_in_doc(text):
                if word not in in_code:
                    errors.append(f"{name}:{line_of(text, at)}: not in the code any more: {word}")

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
        code = code_of(head)
        for path in code:
            if not (ROOT / path).exists():
                errors.append(f"{name}: `code` names a missing path: {path}")
        if code and head.get("verified") != fingerprint(code):
            stale = f"{name}: stale: its code changed since the two were compared"
            (errors if any(under(c, code) for c in changed) else warnings).append(stale)

    for w in warnings:
        print(f"warning: {w}")
    for e in errors:
        print(f"error: {e}")
    if any(": stale: " in line for line in warnings + errors):
        print("stale: compare the doc with its code, correct it, then run this with --verified <doc>")
    print(f"{len(files)} files checked: {len(errors)} errors, {len(warnings)} warnings")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
