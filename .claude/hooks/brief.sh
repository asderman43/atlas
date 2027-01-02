#!/usr/bin/env bash
# SessionStart hook: tells a new chat where things stand, in at most about 15 lines:
# branch, what is uncommitted or unpushed, the branch's plan and its "Now" section.
#
#   bash .claude/hooks/brief.sh          plain text, to read yourself
#   bash .claude/hooks/brief.sh --hook   JSON: context for Claude, a message for the user
#
# Reads only what is on this machine (no network), and always exits 0: a chat must
# start even where this fails.

where=.
if [ "$1" = "--hook" ]; then
    # The session's folder. Not CLAUDE_PROJECT_DIR: that can be another checkout.
    input=$(cat)
    cwd=$(printf '%s' "$input" | grep -oE '"cwd"[[:space:]]*:[[:space:]]*"([^"\\]|\\.)*"' | head -n 1 | sed -E 's/^"cwd"[[:space:]]*:[[:space:]]*"//; s/"$//; s/\\\\/\//g')
    [ -n "$cwd" ] && where=$cwd
fi
root=$(git -C "$where" rev-parse --show-toplevel 2>/dev/null) || exit 0
cd "$root" 2>/dev/null || exit 0

# The plan of branch $1: the one whose front matter names it (`branch: feature/x`),
# else the one with the branch's name, without `feature/`.
plan_of() {
    local plan
    for plan in docs/plans/*.md; do
        [ -f "$plan" ] || continue
        if head -n 10 "$plan" | tr -d '\r' | grep -qxF "branch: $1"; then
            printf '%s' "$plan"
            return
        fi
    done
    plan="docs/plans/${1#*/}.md"
    [ -f "$plan" ] && printf '%s' "$plan"
}

brief() {
    local branch upstream counts ahead behind changed plan status now
    branch=$(git branch --show-current)
    if [ -z "$branch" ]; then
        echo "On no branch (detached at $(git rev-parse --short HEAD))."
    else
        echo "Branch: $branch"
    fi

    changed=$(git status --porcelain | wc -l | tr -d ' ')
    [ "$changed" -gt 0 ] && echo "Uncommitted: $changed files, only on this machine"

    if [ -n "$branch" ]; then
        upstream=$(git rev-parse --abbrev-ref '@{upstream}' 2>/dev/null)
        # Pushed without -u: no upstream set, but it is on origin.
        if [ -z "$upstream" ] && git rev-parse -q --verify "refs/remotes/origin/$branch" > /dev/null; then
            upstream=origin/$branch
        fi
        if [ -z "$upstream" ]; then
            echo "Never pushed: this branch is only on this machine"
        else
            counts=$(git rev-list --left-right --count "HEAD...$upstream" 2>/dev/null)
            read -r ahead behind <<< "$counts"
            [ "${ahead:-0}" -gt 0 ] && echo "Unpushed: $ahead commits, only on this machine"
            [ "${behind:-0}" -gt 0 ] && echo "Behind $upstream by $behind commits (as of the last fetch)"
        fi

        plan=$(plan_of "$branch")
        if [ -n "$plan" ]; then
            status=$(head -n 10 "$plan" | tr -d '\r' | sed -n 's/^status: //p' | head -n 1)
            echo "Plan: $plan (${status:-no status})"
            now=$(tr -d '\r' < "$plan" | awk '/^## /{on = ($0 == "## Now"); next} on && NF' | head -n 10 | cut -c1-300)
            [ -n "$now" ] && printf 'Now:\n%s\n' "$now"
        else
            echo "Plan: none for this branch"
        fi
    fi

    # The working branches, from the notes. Nothing without Python.
    if [ -f scripts/notes.py ]; then
        for python in python3 python; do
            "$python" -c '' > /dev/null 2>&1 && "$python" scripts/notes.py --brief && break
        done
    fi

    if [ -d .githooks ] && [ "$(git config core.hooksPath)" != .githooks ]; then
        echo "Git hooks are off here. On: git config core.hooksPath .githooks"
    fi
}

# As the inside of a JSON string.
json() {
    tr -d '\r' | tr '\t' ' ' | tr -d '\000-\011\013-\037' | sed 's/\\/\\\\/g; s/"/\\"/g' | awk 'NR > 1 {printf "\\n"} {printf "%s", $0}'
}

text=$(brief 2>/dev/null)
if [ "$1" = "--hook" ]; then
    body=$(printf '%s\n' "$text" | json)
    printf '{"systemMessage":"%s","hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"Where things stand in this repo, from .claude/hooks/brief.sh:\\n%s"}}\n' "$body" "$body"
else
    printf '%s\n' "$text"
fi
exit 0
