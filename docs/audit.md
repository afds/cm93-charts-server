# Audit — 2026-12-14

Whole-repo review. Assumed load: one boat — one or a few browsers on a LAN
hitting `cm93-server`, ~30k cells on disk. Each item is fixed in its own commit
(subject starts with `audit #N`).

| # | Finding | Status |
|---|---------|--------|
| 1 | Nothing committed; `test.har` (SignalK session cookies) in repo root | fixed — `*.har` ignored, initial commit |
| 2 | Server selected tile features via the batch binner, whose `max_tiles_per_feature` guardrail dropped large polygons (land, depth areas) at high zoom / fallback bands → blank areas | fixed |
| 3 | Tile handler ignored `--min-zoom` / `--max-zoom` (accepted z ≤ 24) | fixed — 404 outside range |
| 4 | Cell load errors / truncations were silent in the server | fixed — logged to stderr |
| 5 | Cell + dictionary discovery duplicated in server and CLI, and the copies disagreed (extensions, single-file filter) | fixed — one copy in `cm93_decode::discover` |
| 6 | Every tile request deep-copied all features of every overlapping cell | fixed — features borrowed, no copy |
| 7 | Cell cache cleared *entirely* when full → re-decode storms while panning | fixed — FIFO, one cell at a time |
| 8 | Real-chart parity tests never run in CI | partly fixed — CM93 is proprietary, so CI cannot carry a fixture; `make test` used a relative path that made the real-chart tests silently skip, now absolute |
| 9 | Index build decoded every full cell just to read its header bounds | fixed — `load_bounds` reads 42 bytes per cell; startup 8.0 s → 0.32 s on cm93_2015 |
| 10 | `REPLACE_ME` repository placeholder, README links to a sibling checkout, unused deps | fixed — placeholder and sibling links removed; dropped unused `cm93-mbtiles`/`serde` (server), `rstest`, `proptest`, tower-http `trace` |

# Audit — 2026-12-27

Compared with OpenCPN's `cm93.cpp` and Freeboard-SK's S-57 renderer, on the
cm93_2015 charts. The C++ tiler shares #11–#14, #16 and #17, so parity with it
hid them. They are fixed in the server only; the CLI output is unchanged.

| # | Finding | Status |
|---|---------|--------|
| 11 | Only the first of each group of soundings was kept (27,330 of 16.6 M), without its depth | fixed |
| 12 | Vertices outside a tile were moved onto its edge, bending lines and drawing false ones along it | fixed — cut at the edge |
| 13 | `COLMAR` never became `COLOUR`, and enum value 1 became `true` | fixed |
| 14 | Unsigned `aWORD10` values above 3276.7 turned negative | fixed |
| 15 | The style swapped red and green lateral buoys | fixed |
| 16 | A polygon's rings after the first were misplaced (the cursor was reset after `ClosePath`) | fixed |
| 17 | Tiles stayed blank where the preferred band has a cell but charts nothing | fixed — bands are quilted |
| 18 | Cells crossing the antimeridian got a box around the rest of the world | fixed |
| 19 | 8,124 cells exist in two editions; both were drawn | fixed — the newest is used |
| 20 | Tile layers do not use S-57 names, so Freeboard's S-52 renderer cannot draw them | fixed — S-57 classes and OpenCPN's substitutions |
| 21 | Bands are finer per zoom than OpenCPN's scale thresholds, which clutters overviews | fixed |
| 22 | The cell cache is bounded by count, not bytes; tiles are not cached | open |
| 23 | The style has no layer for wrecks, most buoys and beacons, or intertidal areas | fixed — and an area without a depth now counts as drying, not deep |
| 24 | `.xz` and lowercase-extension cells are ignored | open |
