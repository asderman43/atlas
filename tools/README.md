# Tools

One uv project, a folder for each tool. Start one from here with `uv run NAME`, or from the
repository's root with `uv run --project tools NAME`.

- [texture_maker](texture_maker/README.md): makes a terrain texture out of a picture of ground or rock

Tests of all: `uv run --project tools python -m unittest discover -s tools` (from the root).
