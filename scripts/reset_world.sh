#!/usr/bin/env bash
# Deletes the saved world, so the next start generates it fresh.
#
#   scripts/reset_world.sh          # slot 1: saves/world.bvs and saves/world.regions/
#   scripts/reset_world.sh --all    # every slot (1-4), and the .unloaded copies
#                                   # older builds moved aside
#
# Follows ATLAS_SAVE like the game does (slot 1's file; slots 2-4 add -2..-4).
# Close the game first: it saves on exit and would write the world back.
set -euo pipefail

cd "$(dirname "$0")/.."
base="${ATLAS_SAVE:-saves/world.bvs}"
dir=$(dirname "$base")
stem=$(basename "$base")
ext="${stem##*.}"
stem="${stem%.*}"

slots=("$dir/$stem")
if [[ "${1:-}" == "--all" ]]; then
    for n in 2 3 4; do slots+=("$dir/$stem-$n"); done
elif [[ $# -gt 0 ]]; then
    echo "usage: $0 [--all]" >&2
    exit 1
fi

if pgrep -x atlas >/dev/null; then
    echo "the game is running: close it first (it saves on exit)" >&2
    exit 1
fi

removed=0
for s in "${slots[@]}"; do
    targets=("$s.$ext" "$s.regions")
    [[ "${1:-}" == "--all" ]] && targets+=("$s.$ext.unloaded"* "$s.regions.unloaded"*)
    for t in "${targets[@]}"; do
        if [[ -e "$t" ]]; then
            rm -rf -- "$t"
            echo "removed $t"
            removed=$((removed + 1))
        fi
    done
done
[[ $removed -eq 0 ]] && echo "no saved world to remove"
exit 0
