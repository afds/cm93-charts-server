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
