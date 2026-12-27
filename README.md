# cm93-rs

A Rust rewrite of the C++ `cm93-tiler` — a decoder and tile server for
Jeppesen CM93 v2 vector charts. The full design and rationale live in that
project's `docs/rust_rewrite_design.md` (not part of this repo).

## Status

The full pipeline is ported and parity-checked against the C++ reference:
decode → normalize → tile → MBTiles, plus a `cm93` CLI and a runtime XYZ tile
server. Remaining work is hardening (rate limiting, Prometheus metrics, WMTS
adapter, graceful shutdown, packaging) and the optional `normalize`/`validate`
CLI subcommands.

| Crate          | Maps from (C++)                              | Status |
|----------------|----------------------------------------------|--------|
| `cm93-decode`  | `decode.cpp`, `cell.cpp`, `dictionary.cpp`   | ✅ done |
| `cm93-normalize` | `normalizer.cpp`                           | ✅ done |
| `cm93-tile`    | `binning`, `quantization`, `tile_index`, `geometry_encoder`, `tile_layer_builder` | ✅ done |
| `cm93-mbtiles` | `mbtiles_sink.cpp`                           | ✅ done |
| `cm93-cli`     | `main.cpp` (`tile`, `inspect`)               | ✅ done |
| `cm93-server`  | new — runtime XYZ tile server                | ✅ done |

## Quick start

Needs a Rust toolchain (edition 2024, i.e. Rust ≥ 1.85; developed on 1.96) and
a local CM93 v2 dataset (the directory containing `CM93OBJ.DIC`).

```bash
# Point ./charts at your CM93 dataset (once per machine; ./charts is gitignored).
make charts CM93_DIR=/path/to/cm93_2015

make build      # release build of the whole workspace
make test       # run all tests (real-chart tests use ./charts if present)
make serve      # run the tile server against ./charts on 0.0.0.0:8080
```

`make serve` prints a `listening on …` line once it has indexed the dataset
(about 0.3 s for ~30k cells). Override any setting on the command line:

```bash
make serve LISTEN=0.0.0.0:9000 MAXZOOM=14 CELLCACHE=2000
```

Run `make help` to list every target and the current config. To serve charts to
SignalK / Freeboard-SK, see [`cm93-server`](#cm93-server) below.

## `cm93-decode`

Takes a raw CM93 cell file plus a `Dictionary` and produces a decoded `Cell`.
It is a faithful port of the C++ decoder — the same XOR substitution table, the
same `desc_len` over-counts-by-4 accounting, and the same tolerant handling of
the ~3 known-corrupt cells in `cm93_2015`. Corrupt cells return
`CellLoad::Truncated { reason, .. }` rather than aborting; well-formed cells
return `CellLoad::Complete`.

```rust
use cm93_decode::{load_cell, CellLoad};

match load_cell(path)? {
    CellLoad::Complete(cell)            => { /* cell.features ... */ }
    CellLoad::Truncated { cell, reason } => { /* log reason, use partial cell */ }
}
```

## Build & test (raw cargo)

The Makefile just wraps cargo; the underlying commands are:

```bash
cargo build --workspace
cargo test  --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Examples below use `./charts` (the symlink) for dataset paths; substitute an
absolute path if you prefer not to create the symlink.

### Parity against real charts

The decoder is validated against the original C++ binary on the real
`cm93_2015` corpus. With a local dataset:

```bash
# Cross-check load/fail counts against `cm93-tiler inspect`:
cargo run -p cm93-decode --example scan -- ./charts/<subdir>

# Inspect a single cell's load outcome:
cargo run -p cm93-decode --example probe -- ./charts/<subdir>/A/<cell>.A

# Integration test over a 50-cell sample (skips cleanly if data absent):
CM93_REAL_CHART_DIR=$PWD/charts cargo test -p cm93-decode --test real_data
```

On the reference corpus, `cm93-decode` agrees with the C++ decoder cell-for-cell
(e.g. the corrupt `02870471.F` truncates at feature 42 with
`obj_desc_bytes=56417` in both).

## `cm93-normalize`

Turns a decoded `Cell` into geographic `NormalizedFeature`s: inverse-Mercator
point transform, dateline-continuous polyline/polygon assembly, ring validation,
and the attribute TLV decoder (types `B`/`I`/`G`/`W`/`R`/`S`/`C`/`L`). Tolerant
by design — bad indices, unclosed rings, and truncated attribute payloads emit a
warning and drop the affected piece.

Validated by replicating the C++ `inspect` per-class geometry aggregation:

```bash
# Diff Rust vs C++ per-class point/line/polygon/3d counts over a dataset:
cargo run -p cm93-normalize --example inspect -- ./charts/00300420
cm93-tiler inspect ./charts/00300420 --format json
```

On the `00300420` subtree (8172 cells, 5,155,751 features, 180 classes), the
Rust normalizer matches the C++ binary exactly: every class's
point/line/polygon/3D/empty count and class name is identical. Over the full
corpus (30,097 cells, 24,394,702 features, 186 classes) the match is exact.

## `cm93-tile`

Bins normalized features to XYZ tiles across a zoom range, quantizes geometry to
the tile-local grid, encodes MVT `MoveTo`/`LineTo`/`ClosePath` command streams
(with exterior-clockwise ring orientation), maps CM93 classes to layer names,
and assembles `vector_tile` protobuf tiles (hand-written `prost` schema, no
`protoc` build dependency). The batch entry point is [`tile_features`]; the
server path calls [`encode_tile`] for one coordinate.

Validated by **byte-identical** comparison against the C++ loose-tile output:

```bash
# C++ reference tiles for one cell:
cm93-tiler --dictionary <dict> tile <cell> --output-dir /tmp/cpp --zoom 6-14
# Rust pipeline, compared tile-for-tile (byte + structural):
cargo run -p cm93-tile --example tile_parity -- <cell> <dict> /tmp/cpp 6 14
```

Across multiple cells and scale bands (~18,600 tiles, including a dense 140k-feature
cell over z6–14), every tile the Rust pipeline produces is **byte-for-byte
identical** to the C++ MVT output — same tile set, geometry commands, key/value
pools, tag indices, and feature ordering.

## `cm93-mbtiles`

Writes rendered tiles to an MBTiles 1.3 SQLite bundle (`rusqlite` with bundled
SQLite + `flate2` gzip): same schema and PRAGMAs as the C++, the same XYZ→TMS
y-flip on insert, gzipped PBF payloads, batched transactions, `--resume` mode,
and the same metadata rows (`bounds`, `center`, `minzoom`/`maxzoom`, and the
`json` `vector_layers` list both Signal K plugins parse). Feed it the protobuf
bytes from `cm93-tile`; it owns gzip + persistence.

Validated against a C++-produced `.mbtiles` for the same cell
(`examples/mbtiles_parity.rs`): identical tile count, every tile's gunzipped MVT
payload identical, correct TMS placement, and all compared metadata keys equal.

## `cm93-cli`

The `cm93` binary wires the whole pipeline together with `clap`:

```bash
cm93 [--dictionary <dir>] tile <source> --mbtiles out.mbtiles --zoom 6-14
cm93 [--dictionary <dir>] inspect <source> --format json|text
```

`tile` discovers cells (recursively, by extension) and the dictionary, then runs
decode → normalize → bin → encode → MBTiles in ingest-cell order (overlapping
cells last-write-wins). `inspect` prints the per-class geometry summary.

End-to-end validated against the C++ `cm93-tiler`: for both a single cell and a
multi-cell directory (27,542 unique tiles after overlap dedup), the Rust CLI's
MBTiles output has identical tile coordinates, identical gunzipped payloads, and
matching metadata. `inspect --format json` matches the C++ class-by-class.

## `cm93-server`

A runtime tile server (axum + tokio). It inverts the batch pipeline: an `rstar`
R-tree indexes cells by their WGS84 bounds, so a tile request finds the
overlapping cells, decodes + normalizes them (a bounded in-memory cache — see
below), and renders just that coordinate through the shared `cm93-tile`
pipeline. CPU-bound rendering runs on `spawn_blocking`.

### Scale-band selection

CM93 ships overlapping coverage at multiple **scale bands** (Z/A/B/…/G, world
overview → harbour detail; measured cell spans 40° down to ~0.33°). Drawing them
all at once double- or triple-draws every coastline and sounding at slightly
different fidelity. The server instead renders each place from a **single band**,
chosen by zoom as in OpenCPN (z0–5→Z, 6–8→A, 9→B, 10→C, 11–12→D, 13–14→E, 15→F,
16+→G), and from coarser bands only where that one charts nothing.

A cell's bounding box says little about what it charts: most of a harbour cell is
usually empty. So tiles are **quilted**. The preferred band is drawn first, and
each coarser band adds only what lies in the area still uncharted. A band charts
an area where it has land or water polygons (`DEPARE`, `DRGARE`, `LNDARE`,
`ITDARE`). No place is drawn twice, and none is left blank while any band covers
it.

If the dataset holds several editions of a cell (the same file name in different
directories), the most recently dated one is used.

```bash
make serve                       # against ./charts on 0.0.0.0:8080
# or directly:
cm93-server <source> [--dictionary <dir>] --listen 0.0.0.0:8080 --max-zoom 16
```

### Routes

| Path | Purpose |
|------|---------|
| `/tiles/{z}/{x}/{y}.pbf` | gzipped MVT vector tile (`204 No Content` when empty, `404` outside `--min-zoom`..`--max-zoom`) |
| `/style.json` | a minimal MapLibre GL style that references this server's tiles — point a vector client at this single URL |
| `/fonts/{fontstack}/{range}.pbf` | glyphs for the style's labels (Noto Sans, [OFL](crates/cm93-server/fonts/OFL.txt); Latin only) |
| `/tilejson.json` | TileJSON 3.0 metadata |
| `/healthz` / `/readyz` | liveness / readiness (`readyz` is 503 until the cell index is built) |

Responses carry permissive CORS headers (`access-control-allow-origin: *`,
any `GET`) so a browser client served from a different origin (e.g. SignalK on
`:3000`) can fetch tiles cross-origin.

The tiles URL advertised by `/style.json` and `/tilejson.json` is derived from
each request's `Host` header (honoring `X-Forwarded-Proto` behind a TLS proxy),
so it always points back at the address the client actually used — never the
`0.0.0.0` bind wildcard. This is what makes binding to `0.0.0.0` safe: a browser
reaching the server at `localhost:8080` gets a style whose source is
`http://localhost:8080/...`, not an unreachable `http://0.0.0.0:8080/...`.

### `--cell-cache N`

The expensive part of rendering is turning a cell file into normalized features
(read → XOR-decode → parse → normalize). The server caches that result per cell
so repeated requests in the same area reuse it. `--cell-cache N` (default 256)
is **how many decoded cells to keep in memory**. Larger = fewer re-decodes when
panning, more RAM. When full, the oldest-loaded cell is evicted (FIFO, counting
*cells*, not bytes); a byte-budgeted LRU is planned (design §9.1).

### `--detail N`

Shows finer charts at lower zooms, like the CM93 detail slider in OpenCPN: from
`-5` (least) to `5` (most), default 0. More detail means more clutter and slower
tiles when zoomed out. With `make`: `make serve DETAIL=2`. Browsers keep
tiles for five minutes, so a change may take that long to show.

### The `/style.json` style

These are vector tiles, not pre-rendered images — a client needs a style to draw
them. The served style paints the real CM93 layer set: water shaded by charted
depth (`DEPARE` / `DRVAL1`), land and built-up areas, coastlines and depth
contours, plus rocks, wrecks, buoys, beacons, and lights as point symbols.
Soundings are labelled with their depth in metres; where labels collide the
shallower one stays. The label font comes from this server too. It is
intentionally minimal, for general MapLibre clients and QGIS; Freeboard-SK draws
the tiles with its own S-52 symbols (see below).

### Using it with SignalK / Freeboard-SK

Tile layers are named by S-57 class (`DEPARE`, `BOYLAT`, …) and attributes follow
S-57, with the substitutions OpenCPN makes. Freeboard-SK therefore draws them
with its own S-52 symbols, and its depth and layer settings apply.

1. Install **Charts** (`@signalk/charts-plugin`) from the SignalK Appstore.
2. Add an **online chart provider** in its settings:

   | Setting | Value |
   |---------|-------|
   | Map source / server type | `S-57` |
   | Format | `pbf` |
   | URL | `http://<host>:8080/tiles/{z}/{x}/{y}.pbf` |
   | Minimum / maximum zoom | `1` / `16` (the server's `--max-zoom`) |
   | Proxy through signalk server | off |
   | Vector Map Style | empty |

`<host>` must be reachable from the *browser*, not just from the SignalK server.
If SignalK is served over HTTPS, the browser blocks plain HTTP tiles: turn the
proxy on, and **Cache proxied tiles** off.

Freeboard's **Settings → Map → Vector Charts → Layers** picks which optional
features appear.

Freeboard's renderer does not draw area fill patterns, draws complex lines as
plain dashes, and rounds soundings to whole metres until about zoom 15 (2.6 m
reads 3).

### Differences from the batch CLI

`cm93 tile` stays byte-matched to the C++ tiler. The server follows OpenCPN
instead, so its tiles differ:

- every sounding is a point with a `DEPTH` in metres (the C++ keeps only the
  first of each group, without its depth);
- layers are named by S-57 class, with OpenCPN's class and attribute changes
  (`cm93_normalize::opencpn`);
- `COLMAR` codes become an S-57 `COLOUR`, and enum value 1 stays a number;
- geometry is cut at the tile edge, where the C++ moves outside vertices onto it;
- inner polygon rings are placed as the MVT spec asks;
- an aid without a name is labelled by its description (`INFORM`), as in OpenCPN,
  but without what it merely looks like ("Metal", "Height: 8m"). The whole stays
  in `INFORM`, and `_infnam` marks these aids;
- scale bands are quilted (see above).

`tests/serve.rs` checks that the server still draws what the batch does for a
single cell.
