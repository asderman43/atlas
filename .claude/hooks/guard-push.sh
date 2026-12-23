#!/usr/bin/env bash
# PreToolUse hook: refuses a `git push` to master or dev, and any force push.
# Reads the tool call as JSON on stdin; exit 2 blocks it and shows stderr.
# It guards against slips, not against someone set on getting round it: the
# real protection is a branch rule on GitHub.
input=$(cat)
command=$(printf '%s' "$input" | grep -oE '"command"[[:space:]]*:[[:space:]]*"([^"\\]|\\.)*"' | head -n 1 | sed -E 's/^"command"[[:space:]]*:[[:space:]]*"//; s/"$//; s/\\n/ ; /g; s/\\"/"/g')

# Where the command runs. Not CLAUDE_PROJECT_DIR: in a worktree session that can be
# the main checkout, on another branch.
where=$(printf '%s' "$input" | grep -oE '"cwd"[[:space:]]*:[[:space:]]*"([^"\\]|\\.)*"' | head -n 1 | sed -E 's/^"cwd"[[:space:]]*:[[:space:]]*"//; s/"$//; s/\\\\/\//g')

# Each push on its own, up to the next separator.
pushes=$(printf '%s' "$command" | grep -oE 'git(\.exe)?["'"'"']?([[:space:]]+-[^[:space:]]+([[:space:]]+[^-[:space:]][^[:space:]]*)?)*[[:space:]]+push([[:space:]][^;&|()]*)?')
[ -z "$pushes" ] && exit 0

refuse() {
    echo "Refused: $1. Push a feature branch and open a PR into dev (docs/guides/agent-workflow.md)." >&2
    exit 2
}

while IFS= read -r push; do
    args=" ${push#*push} "
    args=${args//[\"\']/ }
    if printf '%s' "$args" | grep -qE '[[:space:]](--force[^[:space:]]*|-[a-zA-Z]*f[a-zA-Z]*|--mirror|\+[^[:space:]]+)[[:space:]]'; then
        refuse "force push"
    fi
    if printf '%s' "$args" | grep -qE '[[:space:]](--all|--branches)[[:space:]]'; then
        refuse "pushing every branch would push master and dev"
    fi
    if printf '%s' "$args" | grep -qE '[[:space:]:](refs/heads/)?(master|dev)[[:space:]]'; then
        refuse "push to master or dev"
    fi
    # No branch named: git pushes the current one.
    names=$(printf '%s' "$args" | tr -s '[:space:]' '\n' | grep -vE '^(-.*)?$' | wc -l)
    if [ "$names" -lt 2 ] || printf '%s' "$args" | grep -qE '[[:space:]]HEAD[[:space:]]'; then
        case "$(git -C "${where:-.}" branch --show-current 2>/dev/null)" in
            master | dev) refuse "the current branch is master or dev" ;;
        esac
    fi
done <<< "$pushes"
exit 0
