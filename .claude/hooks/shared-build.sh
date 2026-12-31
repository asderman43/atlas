#!/usr/bin/env bash
# PreToolUse hook: before the first command that may build in a git worktree, lets it share
# the main checkout's build (scripts/shared_build.py). Says nothing and never blocks: a
# worktree that can't share builds in its own target/.
input=$(cat)
case "$input" in *cargo* | *check_changed* | *perf.py* | *"git commit"*) ;; *) exit 0 ;; esac
where=$(printf '%s' "$input" | grep -oE '"cwd"[[:space:]]*:[[:space:]]*"([^"\\]|\\.)*"' | head -n 1 | sed -E 's/^"cwd"[[:space:]]*:[[:space:]]*"//; s/"$//; s/\\\\/\//g')
root=$(git -C "${where:-.}" rev-parse --show-toplevel 2>/dev/null) || exit 0
# A worktree's .git is a file; the main checkout's is a folder.
[ -f "$root/.git" ] && [ -f "$root/scripts/shared_build.py" ] || exit 0
head -n 1 "$root/.cargo/tree.toml" 2>/dev/null | grep -qE "^# tree [0-9]+ " && head -n 1 "$root/.cargo/tree.toml" | grep -qF " $root" && exit 0
python=$(command -v python3 || command -v python) || exit 0
"$python" "$root/scripts/shared_build.py" > /dev/null 2>&1
exit 0
