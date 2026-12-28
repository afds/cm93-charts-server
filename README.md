# cm93-rs

Serves CM93 v2 vector charts as XYZ tiles to SignalK and
[Freeboard-SK](https://github.com/SignalK/freeboard-sk).

`cm93-server` reads the CM93 files directly and makes each `{z}/{x}/{y}` vector
tile when the browser asks for it. There is nothing to convert first: point it at
your chart directory and it is ready in under a second. SignalK's Charts plugin
lists it as an S-57 chart, and Freeboard-SK draws the tiles with its own nautical
symbols, so its depth, layer and colour settings apply.

- **Follows OpenCPN**: the same choice of chart scale for each zoom, the same
  detail setting, and the same translation of CM93 objects to S-57.
- **No gaps between scales**: where the detailed chart is empty, coarser ones
  fill in, without drawing any place twice.

> [!WARNING]
> Not for navigation. The charts may be out of date, and the drawing has not
> been fully checked against OpenCPN.

You need your own copy of the charts; none are included. The server is meant to
run on a Raspberry Pi, but has not been measured on one yet.

## Quick start

You need a Rust toolchain (developed on 1.96) and a CM93 v2 dataset: the
directory that contains `CM93OBJ.DIC`.

```bash
make charts CM93_DIR=/path/to/cm93   # once: links ./charts to your dataset
make build
make serve                           # http://0.0.0.0:8080
```

It is ready when it prints `listening on …`. After updating the code, run
`make build` again: `make serve` does not rebuild an existing binary.

## Show the charts in Freeboard-SK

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

3. Open Freeboard-SK and turn the chart on in its chart list.

`<host>` is the address *the browser* uses to reach the server. `localhost` works
only on the machine itself; use its network address for tablets and phones.

If SignalK is served over HTTPS, the browser blocks plain HTTP tiles. Turn the
proxy on, and **Cache proxied tiles** off.

**Something missing?** Soundings and other optional features appear only when
ticked under **Settings → Map → Vector Charts → Layers**.

Freeboard-SK itself does not draw area fill patterns, draws complex lines as plain
dashes, and rounds soundings to whole metres until about zoom 15 (2.6 m reads 3).

## Server options

```bash
cm93-server <charts> [options]
```

| Option | `make serve` | Default | Meaning |
|--------|--------------|---------|---------|
| `--listen` | `LISTEN=` | `0.0.0.0:8080` | Address and port |
| `--min-zoom` | `MINZOOM=` | `0` | Lowest zoom served |
| `--max-zoom` | `MAXZOOM=` | `16` | Highest zoom served |
| `--detail` | `DETAIL=` | `0` | From `-5` to `5`. Higher shows finer charts when zoomed out, but is more cluttered and slower |
| `--cell-cache` | `CELLCACHE=` | `256` | Decoded chart files kept in memory. More makes panning faster and uses more RAM |
| `--dictionary` | – | found automatically | Directory with `CM93OBJ.DIC` |

For example, `make serve LISTEN=0.0.0.0:9000 DETAIL=2`. Browsers keep tiles for
five minutes, so a change of `--detail` may take that long to show.

`--cell-cache` counts files, not bytes, so memory use depends on how dense the
charts are.

### Routes

| Path | Returns |
|------|---------|
| `/tiles/{z}/{x}/{y}.pbf` | A gzipped vector tile (MVT); `204` when empty, `404` outside the zoom range |
| `/style.json` | A MapLibre style that uses this server |
| `/tilejson.json` | TileJSON 3.0 metadata |
| `/fonts/{fontstack}/{range}.pbf` | Glyphs for the style: Noto Sans, Latin only ([OFL](crates/cm93-server/fonts/OFL.txt)) |
| `/healthz`, `/readyz` | Liveness and readiness |

Any website may fetch the tiles (CORS is open), and there is no login. Keep the
server on your own network.

## How charts are chosen

CM93 covers the same place at up to eight scales, from world overview (Z) to
harbour (G). The zoom picks one, using OpenCPN's thresholds:

| Zoom | 0–5 | 6–8 | 9 | 10 | 11–12 | 13–14 | 15 | 16+ |
|------|-----|-----|---|----|-------|-------|----|-----|
| Scale | Z | A | B | C | D | E | F | G |

That scale is drawn first. Each coarser one then fills only the area still without
land or water. If the dataset holds several editions of a chart file, the newest
is used.

Tile layers are named by S-57 class (`DEPARE`, `BOYLAT`, …) with S-57 attributes,
depths in metres. Aids to navigation without a name are labelled from their
description, leaving out what they merely look like ("Metal", "Height: 8m"); the
full text stays in `INFORM`.

## Other uses

### QGIS and MapLibre

Give the client the style's address, `http://<host>:8080/style.json`. It shades
water by depth and shows land, coastlines, depth contours, soundings in metres,
rocks, wrecks, buoys, beacons and lights. It is simpler than what Freeboard-SK
draws.

### MBTiles files

```bash
cm93 tile <charts> --mbtiles out.mbtiles --zoom 6-14
cm93 inspect <charts> --format text    # or json: what a dataset contains
```

Or `make tile OUT=out.mbtiles ZOOM=6-14` and `make inspect`.

**For Freeboard-SK, use the server.** The MBTiles output is an older format: its
layers do not use S-57 names, most soundings are missing and the rest have no
depth, and overlapping scales overwrite each other instead of being combined.

## Development

| Crate | Does |
|-------|------|
| `cm93-decode` | Finds and reads CM93 files, tolerating damaged ones |
| `cm93-normalize` | Turns them into geographic features; `opencpn` holds the S-57 translation |
| `cm93-tile` | Cuts features into vector tiles; `chart` combines the scales |
| `cm93-mbtiles` | Writes MBTiles files |
| `cm93-server` | The tile server |
| `cm93-cli` | The `cm93` command |

```bash
make check    # formatting, clippy and all tests
make help     # every target
```

Tests on real charts use `./charts`, and are skipped without it. CM93 data is
proprietary, so it must not be committed and CI runs without it.

[docs/audit.md](docs/audit.md) lists known problems and what has been fixed.

## License

Apache-2.0
