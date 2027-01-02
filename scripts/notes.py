#!/usr/bin/env python3
"""The notes that belong to no branch: Mia's list and journal, Stefan's and Lajos's books.

They lie in one folder outside the repository, `atlas-notes` beside the main checkout, so every
branch and every worktree reads and writes the same ones, and none of it is published. Another place:
`git config atlas.notes FOLDER`. Nothing here travels by git.

    python scripts/notes.py                        the TODO list, working branches first
    python scripts/notes.py add SECTION NAME TEXT  a line, or a new text for the line NAME
    python scripts/notes.py move NAME SECTION      working, soon, later or parked
    python scripts/notes.py done NAME
    python scripts/notes.py read WHO               stefan, lajos or journal (this month's)
    python scripts/notes.py write WHO TEXT         adds to it, under today's date; TEXT `-`: from stdin
    python scripts/notes.py where                  the folder
    python scripts/notes.py --brief                for the start of a chat (.claude/hooks/brief.sh)
    python scripts/notes.py --guard                a tool call as JSON on stdin: exit 2 if it makes a
                                                   branch without a place (.claude/hooks/guard-branch.sh)

At most three branches are worked on. A fourth is refused unless its text holds `exception: why`.
"""

import contextlib
import json
import os
import re
import shlex
import subprocess
import sys
import time
from dataclasses import dataclass
from datetime import date
from pathlib import Path

SECTIONS = {"working": "Working on", "soon": "Soon", "later": "Later", "parked": "Parked", "done": "Done"}
LIMIT = 3
KINDS = ("feature/", "fix/", "docs/", "experiment/")
LINE = re.compile(r"- ([^\s:]+): (.+) \((\d{4}-\d\d-\d\d)\)$")
HEAD = "# TODO\n\nKept by Mia, through `scripts/notes.py`. A line is `- name: text (date)`.\n"


class Refused(Exception):
    """What was asked for can't be done; the message says why."""


@dataclass
class Item:
    section: str
    name: str
    text: str
    date: str


def outside_hooks():
    """The environment without what git tells its hooks: with GIT_DIR set, `-C` is not listened to."""
    return {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}


def git(folder, *args):
    run = subprocess.run(["git", "-C", str(folder), *args], capture_output=True, env=outside_hooks())
    return run.stdout.decode("utf-8").strip() if run.returncode == 0 else ""


def folder_of(where):
    """The notes' folder for the repository that `where` lies in."""
    chosen = git(where, "config", "atlas.notes")
    if chosen:
        return Path(chosen).expanduser()
    # A worktree's common folder is the main checkout's `.git`.
    common = git(where, "rev-parse", "--path-format=absolute", "--git-common-dir")
    if not common:
        raise Refused(f"not in a git repository: {where}")
    return Path(common).parent.parent / "atlas-notes"


def parse(text):
    """The list's items. A line that can't be read stops everything: writing would lose it."""
    items, section = [], None
    titles = {title: key for key, title in SECTIONS.items()}
    for number, line in enumerate(text.splitlines(), 1):
        line = line.rstrip()
        if line.startswith("## "):
            section = titles.get(line[3:])
            if section is None:
                raise Refused(f"TODO.md:{number}: unknown section: {line[3:]}")
        elif section and line:
            found = LINE.match(line)
            if not found:
                raise Refused(f"TODO.md:{number}: not `- name: text (YYYY-MM-DD)`: {line[:60]}")
            items.append(Item(section, *found.groups()))
    return items


def written(items):
    out = [HEAD]
    for key, title in SECTIONS.items():
        out.append(f"## {title}\n")
        lines = [f"- {i.name}: {i.text} ({i.date})" for i in items if i.section == key]
        out.append("\n".join(lines) + "\n" if lines else "")
    return "\n".join(out)


def load(folder):
    file = folder / "TODO.md"
    return parse(file.read_text(encoding="utf-8")) if file.is_file() else []


def save(file, text):
    """All or nothing, so that no one reads half a file."""
    new = file.with_suffix(".new")
    new.write_text(text, encoding="utf-8", newline="\n")
    os.replace(new, file)


@contextlib.contextmanager
def alone(folder):
    """Two chats may write at the same time: one after the other."""
    folder.mkdir(parents=True, exist_ok=True)
    lock = folder / ".lock"
    until = time.monotonic() + 5
    while True:
        try:
            os.close(os.open(lock, os.O_CREAT | os.O_EXCL))
            break
        except (FileExistsError, PermissionError):  # Windows says the second while it is being deleted
            if time.monotonic() > until:
                raise Refused(f"another chat has been writing for 5 s; if none is, delete {lock}") from None
            time.sleep(0.05)
    try:
        yield
    finally:
        lock.unlink()


def one_line(text):
    return " ".join((sys.stdin.read() if text == "-" else text).split())


def working(items):
    return [i for i in items if i.section == "working"]


def has_room(items):
    return len([i for i in working(items) if "exception:" not in i.text]) <= LIMIT


def change(folder, name, section, text=None):
    """Puts line `name` in `section`, with a new text if there is one."""
    if section not in SECTIONS:
        raise Refused(f"no section {section}: one of {', '.join(SECTIONS)}")
    if not re.fullmatch(r"[^\s:]+", name):
        raise Refused(f"a name is one word without a colon: {name}")
    with alone(folder):
        items = load(folder)
        old = next((i for i in items if i.name == name), None)
        if text is None and old is None:
            raise Refused(f"no line called {name}")
        text = text or (old.text if old else "")
        if not text:
            raise Refused("a line needs a text")
        new = Item(section, name, text, date.today().isoformat())
        items = [i for i in items if i.name != name] + [new]
        if section == "working" and not has_room(items):
            others = ", ".join(i.name for i in working(items) if i.name != name)
            raise Refused(f"{LIMIT} branches are being worked on: {others}. Park or finish one first, "
                          "or, if the user says it can't wait, write `exception: why` in the text")
        save(folder / "TODO.md", written(items))
    print(f"{SECTIONS[section]}: {name}: {text}")


def page(folder, who):
    if who == "journal":
        return folder / "journal" / f"{date.today():%Y-%m}.md"
    if who in ("stefan", "lajos"):
        return folder / f"{who}.md"
    raise Refused(f"no notes of {who}: stefan, lajos or journal")


def read(folder, who):
    file = page(folder, who)
    if not file.is_file():
        raise Refused(f"no such notes on this machine: {file}")
    print(file.read_text(encoding="utf-8"))


def write(folder, who, text):
    file = page(folder, who)
    text = (sys.stdin.read() if text == "-" else text).strip()
    if not text:
        raise Refused("nothing to write")
    today = f"## {date.today().isoformat()}"
    with alone(folder):
        file.parent.mkdir(exist_ok=True)
        old = file.read_text(encoding="utf-8").rstrip() if file.is_file() else f"# {who.capitalize()}"
        last = [line for line in old.splitlines() if line.startswith("## ")][-1:]
        save(file, f"{old}\n\n{text}\n" if last == [today] else f"{old}\n\n{today}\n\n{text}\n")
    print(file)


def unlisted(items):
    """Branches with commits `dev` lacks that no line names. One merged by squash shows too."""
    refs = git(".", "for-each-ref", "--no-merged=origin/dev", "--format=%(refname)", "refs/heads", "refs/remotes/origin")
    branches = {re.sub(r"^refs/(heads|remotes/origin)/", "", ref) for ref in refs.split()}
    return sorted(b for b in branches if b.startswith(KINDS) and b not in {i.name for i in items})


def show(folder):
    items = load(folder)
    for key, title in SECTIONS.items():
        here = [i for i in items if i.section == key]
        print(f"{title} ({len(here)}" + (f", at most {LIMIT})" if key == "working" else ")"))
        for i in here if key != "done" else here[-5:]:
            print(f"  {i.name}: {i.text} ({i.date})")
    stray = unlisted(items)
    if stray:
        print(f"Branches with commits dev lacks that no line names ({len(stray)}; some were merged by squash):")
        print("  " + ", ".join(stray))


def brief(folder):
    if not folder.is_dir():
        print(f"No notes on this machine yet ({folder})")
        return
    slots = [i.name for i in working(load(folder))]
    print(f"Working branches, {len(slots)} (at most {LIMIT}): {', '.join(slots) or 'none'}")
    branch = git(".", "branch", "--show-current")
    if branch.startswith(KINDS) and branch not in slots:
        print("This branch has no place among them (skill `mia`)")


def new_branches(command):
    """The branches a shell command makes, as far as its text says."""
    names = []
    for part in re.split(r"[;&|\n()]+", command):
        try:
            words = shlex.split(part, posix=True)
        except ValueError:
            words = part.split()
        programs = [n for n, word in enumerate(words) if re.fullmatch(r"(.*[/\\])?git(\.exe)?", word)]
        if not programs:
            continue
        words = words[programs[0] + 1:]
        while words and words[0].startswith("-"):  # git's own options; these two take a value
            words = words[2:] if words[0] in ("-C", "-c") else words[1:]
        if not words:
            continue
        verb, rest = words[0], words[1:]
        flags = {"switch": ("-c", "-C", "--create", "--force-create"), "checkout": ("-b", "-B"), "worktree": ("-b", "-B")}
        if verb in flags:
            names += [rest[n + 1] for n, word in enumerate(rest[:-1]) if word in flags[verb]]
        elif verb == "branch" and rest and not rest[0].startswith("-"):
            names.append(rest[0])
    return [name for name in names if name.startswith(KINDS)]


def guard(call):
    """Raises if the tool call makes a branch that has no place."""
    names = new_branches(call.get("tool_input", {}).get("command", ""))
    if not names:
        return
    folder = folder_of(call.get("cwd") or ".")
    if not (folder / "TODO.md").is_file():
        return  # a machine without the notes
    slots = [i.name for i in working(load(folder))]
    for name in names:
        if name not in slots:
            raise Refused(f"{name} has no place among the working branches (at most {LIMIT}): {', '.join(slots) or 'none'}. "
                          "Put the work on the list, under soon or later. To start it now: "
                          "`python scripts/notes.py add working NAME TEXT`, after the user said so (skill `mia`)")


def main(args):
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    try:
        if args == ["--guard"]:
            guard(json.load(sys.stdin))
            return 0
        folder = folder_of(".")
        match args:
            case []:
                show(folder)
            case ["--brief"]:
                brief(folder)
            case ["where"]:
                print(folder)
            case ["add", section, name, text]:
                change(folder, name, section, one_line(text))
            case ["move", name, section]:
                change(folder, name, section)
            case ["done", name]:
                change(folder, name, "done")
            case ["read", who]:
                read(folder, who)
            case ["write", who, text]:
                write(folder, who, text)
            case _:
                print(__doc__)
                return 1
    except Refused as why:
        print(f"Refused: {why}", file=sys.stderr)
        # 2 blocks the tool call when a hook asks; anything else is a plain failure.
        return 2 if args == ["--guard"] else 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
