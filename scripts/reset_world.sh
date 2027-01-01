#!/usr/bin/env bash
# Deletes the saved world, so the next start generates it fresh.
#
#   scripts/reset_world.sh                 # slot 1: data/saves/world/
#   scripts/reset_world.sh --all           # every slot (1-4), and the .unloaded copies
#                                          # of worlds that would not load
#   scripts/reset_world.sh --data DIR      # as the game's own --data
#   scripts/reset_world.sh --save PATH     # as the game's own --save (or ATLAS_SAVE)
#
# The saves from before data/ (saves/) are never touched. Close the game first: it
# saves on exit and would write the world back.
set -euo pipefail

cd "$(dirname "$0")/.."
data=data
base="${ATLAS_SAVE:-}"
all=
while [[ $# -gt 0 ]]; do
    case "$1" in
        --all) all=1; shift ;;
        --data) data="${2:?--data needs a folder}"; shift 2 ;;
        --save) base="${2:?--save needs a path}"; shift 2 ;;
        *) echo "usage: $0 [--all] [--data DIR] [--save PATH]" >&2; exit 1 ;;
    esac
done
base="${base:-$data/saves/world}"
base="${base%/}"

# pgrep on Linux, tasklist on Windows (Git Bash has no pgrep).
if pgrep -x atlas >/dev/null 2>&1 || tasklist 2>/dev/null | grep -qi '^atlas\.exe'; then
    echo "the game is running: close it first (it saves on exit)" >&2
    exit 1
fi

# The game copies saves/ over once, and lists what it did: before that, a world deleted
# here would come from there.
if [[ "$base" == "$data/saves/world" && -e saves/world.bvs ]] && ! grep -qsx world "$data/saves/copied.txt"; then
    echo "note: saves/world.bvs is not copied yet; the next start copies it. For a new world: --fresh"
fi

# What slot $1 has on disk: a world folder, or a file with its .regions/ (the old layout),
# told apart as the game does (src/persist/files.rs).
name=$(basename "$base")
targets=()
add_slot() {
    local dir suffix="$1"
    dir=$(dirname "$base")
    if [[ -d "$base" || ( "$name" != *.* && ! -f "$base" ) ]]; then
        targets+=("$dir/$name$suffix")
    else
        local stem="${name%.*}" ext="${name##*.}"
        [[ "$name" == *.* ]] || ext=bvs
        targets+=("$dir/$stem$suffix.$ext" "$dir/$stem$suffix.regions" "$dir/$stem$suffix.cache")
    fi
}
add_slot ""
if [[ -n "$all" ]]; then
    for n in 2 3 4; do add_slot "-$n"; done
    for t in "${targets[@]}"; do targets+=("$t.unloaded"*); done
fi

# Why $1 isn't a world to delete; nothing if it is. A folder is one if it holds world.bvs or
# chunks/ itself, and no other world: --save may name the folder worlds are kept in, and saves/
# from before data/ has a world.bvs of its own.
not_a_world() {
    local t="$1" other
    [[ -d "$t" && "$t" != *.regions && "$t" != *.cache && "$t" != *.regions.unloaded* ]] || return 0
    # Only a cache: left by a run that never saved.
    [[ "$(ls -A "$t")" != cache ]] || return 0
    if [[ ! -e "$t/world.bvs" && ! -d "$t/chunks" ]]; then
        echo "holds no world.bvs or chunks/"
        return 0
    fi
    other=$(find "$t" -mindepth 1 \( -name '*.bvs' -o -name '*.regions' -o -name chunks \) \
        ! -path "$t/world.bvs" ! -path "$t/chunks" -print -quit)
    [[ -z "$other" ]] || echo "holds more than one world: $other"
}

removed=0
for t in "${targets[@]}"; do
    if [[ -e "$t" ]]; then
        why=$(not_a_world "$t")
        if [[ -n "$why" ]]; then
            echo "left as it is: $t $why" >&2
            continue
        fi
        rm -rf -- "$t"
        echo "removed $t"
        removed=$((removed + 1))
    fi
done
[[ $removed -eq 0 ]] && echo "no saved world to remove"
exit 0
