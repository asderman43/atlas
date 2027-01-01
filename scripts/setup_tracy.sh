#!/usr/bin/env bash
# Puts the official Tracy release matching the game into tools/ (gitignored):
#
#   tools/bin/tracy-capture     records a session to a .tracy file, no GUI
#   tools/bin/tracy-csvexport   a .tracy file's zones, messages, plots as CSV
#   tools/bin/tracy             the GUI (tools/bin/tracy file.tracy, or live)
#
# The version must match the game's tracy-client exactly (the network
# protocol): Bevy 0.20 -> tracy-client 0.19.1 -> tracy-client-sys 0.31.0 ->
# Tracy 0.15.0 (protocol 83). Check after a Bevy upgrade:
#   grep -A1 'name = "tracy-client-sys"' Cargo.lock
#   grep 'Minor\|Patch' ~/.cargo/registry/src/*/tracy-client-sys-<v>/tracy/common/TracyVersion.hpp
set -euo pipefail

VERSION=0.15.0
# GitHub's digest for the release's linux zip.
SHA256=62e6208655d857659cc79e1bea24a190241b10fa88a7f7f88ae2d434725bce39
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TOOLS="$ROOT/tools"
ZIP="$TOOLS/dl/linux-$VERSION.zip"
mkdir -p "$TOOLS/dl" "$TOOLS/bin"

if [ ! -f "$ZIP" ]; then
    curl -sSL -o "$ZIP" "https://github.com/wolfpld/tracy/releases/download/v$VERSION/linux-$VERSION.zip"
fi
echo "$SHA256  $ZIP" | sha256sum -c --quiet

unzip -q -o "$ZIP" -d "$TOOLS/bin"
chmod +x "$TOOLS/bin"/*
# The GUI is an AppImage; unpacked once, it runs without FUSE.
rm -rf "$TOOLS/tracy-gui" "$TOOLS/squashfs-root"
(cd "$TOOLS" && "$TOOLS/bin/tracy-profiler-x86_64.AppImage" --appimage-extract >/dev/null && mv squashfs-root tracy-gui)
ln -sf ../tracy-gui/AppRun "$TOOLS/bin/tracy"

# (-h prints its version first; `|| true`: head closes the pipe early.)
echo "$("$TOOLS/bin/tracy-capture" -h 2>&1 | head -1 || true)"
echo "Tracy $VERSION in $TOOLS/bin (capture, csvexport, tracy = the GUI)"
