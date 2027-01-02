#!/usr/bin/env bash
# PreToolUse hook: refuses to start a feature/, fix/, docs/ or experiment/ branch that has no
# place among the three working branches of the notes (`scripts/notes.py`), or to go back to
# one while all three are taken. It catches slips: a branch made by the desktop app itself doesn't pass here. Where Python is
# missing or the script fails, it lets the command through.
input=$(cat)
case "$input" in *feature/* | *fix/* | *docs/* | *experiment/*) ;; *) exit 0 ;; esac
case "$input" in *switch* | *checkout* | *worktree* | *"branch "*) ;; *) exit 0 ;; esac
script="$(dirname "$0")/../../scripts/notes.py"
[ -f "$script" ] || exit 0
for python in python3 python; do
    "$python" -c '' > /dev/null 2>&1 || continue
    said=$(printf '%s' "$input" | "$python" "$script" --guard 2>&1)
    if [ $? -eq 2 ]; then
        printf '%s\n' "$said" >&2
        exit 2
    fi
    exit 0
done
exit 0
