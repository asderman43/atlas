"""python -m unittest discover -s scripts/tests"""

import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import notes

SCRIPT = Path(notes.__file__)


class Commands(unittest.TestCase):
    def test_new_branches_are_found(self):
        for command in ["git switch -c feature/x origin/dev", "git fetch && git checkout -b feature/x", "git branch feature/x dev",
                        "git -C some/folder switch --no-track -c feature/x", "git worktree add ../w -b feature/x dev",
                        'git switch -c "feature/x"', "git status\ngit switch -C feature/x", "git -c core.pager=cat branch feature/x"]:
            self.assertEqual(notes.new_branches(command), ["feature/x"], command)

    def test_other_commands_are_left_alone(self):
        for command in ["git switch feature/x", "git branch -d feature/x", "git branch --list feature/x", "git push -u origin feature/x",
                        "git switch -c try-it", "echo it's", "git log -c feature/x", "git commit -m 'switch -c feature/x'"]:
            self.assertEqual(notes.new_branches(command), [], command)


class Notes(unittest.TestCase):
    """The script as it is used, in a repository of its own."""

    def setUp(self):
        made = tempfile.TemporaryDirectory()
        self.addCleanup(made.cleanup)
        self.root = Path(made.name) / "atlas"
        self.root.mkdir()
        self.git("init", "-q", "-b", "dev")
        self.notes = Path(made.name) / "atlas-notes"

    def git(self, *args):
        # A commit hook runs these tests with GIT_DIR set: `git init` would then work on the real repository.
        who = ("-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "core.hooksPath=none")
        subprocess.run(["git", *who, *args], cwd=self.root, check=True, capture_output=True, env=notes.outside_hooks())

    def run_it(self, *args, cwd=None, stdin="", env=None):
        """Within this process: to start Python for each call takes most of a test's time."""
        said, wrong = (io.TextIOWrapper(io.BytesIO(), encoding="utf-8", write_through=True) for _ in range(2))
        given = io.TextIOWrapper(io.BytesIO(stdin.encode("utf-8")), encoding="utf-8")
        with (contextlib.chdir(cwd or self.root), mock.patch.dict(os.environ, env or {}), mock.patch.object(sys, "stdin", given),
              contextlib.redirect_stdout(said), contextlib.redirect_stderr(wrong)):
            code = notes.main(list(args))
        return SimpleNamespace(returncode=code, stdout=said.buffer.getvalue(), stderr=wrong.buffer.getvalue())

    def guard(self, command):
        return self.run_it("--guard", stdin=json.dumps({"cwd": str(self.root), "tool_input": {"command": command}}))

    def items(self):
        return {i.name: i for i in notes.load(self.notes)}

    def test_a_line_is_added_changed_moved_and_done(self):
        self.run_it("add", "soon", "a", "one: é")
        self.run_it("add", "soon", "a", "two")
        self.assertEqual([(i.section, i.text) for i in self.items().values()], [("soon", "two")])
        self.run_it("move", "a", "later")
        self.assertEqual((self.items()["a"].section, self.items()["a"].text), ("later", "two"))
        self.run_it("done", "a")
        self.assertEqual(self.items()["a"].section, "done")

    def test_a_fourth_branch_is_refused_unless_excepted(self):
        for name in "abc":
            self.assertEqual(self.run_it("add", "working", f"feature/{name}", "x").returncode, 0)
        before = (self.notes / "TODO.md").read_bytes()
        self.assertEqual(self.run_it("add", "working", "feature/d", "x").returncode, 1)
        self.assertEqual((self.notes / "TODO.md").read_bytes(), before)
        self.assertEqual(self.run_it("add", "working", "feature/d", "x, exception: saves are lost").returncode, 0)
        self.assertEqual(self.run_it("add", "working", "feature/a", "a new text").returncode, 0)

    def test_a_list_that_cannot_be_read_is_not_written_over(self):
        self.notes.mkdir()
        (self.notes / "TODO.md").write_text("## Soon\n\n- by hand, no date\n", encoding="utf-8")
        self.assertEqual(self.run_it("add", "soon", "a", "x").returncode, 1)
        self.assertIn("by hand", (self.notes / "TODO.md").read_text(encoding="utf-8"))

    def test_chats_that_write_at_once_lose_nothing(self):
        runs = [subprocess.Popen([sys.executable, str(SCRIPT), "add", "soon", f"n{n}", "x"], cwd=self.root,
                                 stdout=subprocess.DEVNULL)
                for n in range(6)]
        self.assertEqual([run.wait() for run in runs], [0] * 6)
        self.assertEqual(len(self.items()), 6)

    def test_a_worktree_has_the_same_notes(self):
        self.git("commit", "-q", "--allow-empty", "-m", "x")
        self.git("worktree", "add", "-q", "--detach", "deep/in/wt")
        self.run_it("add", "soon", "a", "x", cwd=self.root / "deep/in/wt")
        self.assertIn("a", self.items())

    def test_a_hooks_git_dir_changes_nothing(self):
        elsewhere = self.root.parent / "other" / "atlas"
        elsewhere.mkdir(parents=True)
        subprocess.run(["git", "init", "-q"], cwd=elsewhere, check=True, env=notes.outside_hooks())
        self.run_it("add", "soon", "a", "x", env={"GIT_DIR": str(elsewhere / ".git"), "GIT_WORK_TREE": str(elsewhere)})
        self.assertIn("a", self.items())
        self.assertFalse((elsewhere.parent / "atlas-notes").exists())

    def test_a_days_notes_go_under_one_date(self):
        self.run_it("write", "stefan", "first")
        self.run_it("write", "stefan", "-", stdin="second: é\n")
        text = (self.notes / "stefan.md").read_text(encoding="utf-8")
        self.assertEqual((text.count("## "), "first" in text, "second: é" in text), (1, True, True))

    def test_a_branch_without_a_place_is_refused(self):
        self.assertEqual(self.guard("git switch -c feature/b").returncode, 0, "no notes on this machine")
        self.run_it("add", "working", "feature/a", "x")
        refused = self.guard("git switch -c feature/b")
        self.assertEqual(refused.returncode, 2)
        self.assertIn(b"feature/a", refused.stderr)
        self.assertEqual(self.guard("git switch -c feature/a").returncode, 0)


if __name__ == "__main__":
    unittest.main()
