# Server

## Options

```bash
cm93-charts-server <charts> [options]
```

| Option | `make serve` | Default | Meaning |
|--------|--------------|---------|---------|
| `--listen` | `LISTEN=` | `0.0.0.0:8080` | Address and port |
| `--min-zoom` | `MINZOOM=` | `0` | Lowest zoom served |
| `--max-zoom` | `MAXZOOM=` | `16` | Highest zoom served |
| `--detail` | `DETAIL=` | `0` | From `-5` to `5`. Higher shows finer charts when zoomed out, but is more cluttered and slower |
| `--cell-cache` | `CELLCACHE=` | `256` | Decoded chart files kept in memory. More makes panning faster and uses more RAM |
| `--dictionary` | – | found automatically | Directory with `CM93OBJ.DIC` |

For example, `make serve CHARTS=/path/to/cm93 LISTEN=0.0.0.0:9000 DETAIL=2`. Browsers keep tiles for
five minutes, so a change of `--detail` may take that long to show.

`--cell-cache` counts files, not bytes, so memory use depends on how dense the
charts are.

## As a service

The Debian package runs the server as the `cm93-charts-server` service. Its settings are in
`/etc/default/cm93-charts-server`: `CM93_CHARTS` is the charts directory, and `CM93_OPTIONS`
takes the options above. To apply changes and see what the server says:

```bash
sudo systemctl restart cm93-charts-server
journalctl -u cm93-charts-server
```

The service runs as its own user, which cannot look into most home directories
("Permission denied"). If your charts are in one, let it run as you: run
`sudo systemctl edit cm93-charts-server`, add these lines with your user name, and restart it.

```ini
[Service]
DynamicUser=no
User=pi
```

## Routes

| Path | Returns |
|------|---------|
| `/tiles/{z}/{x}/{y}.pbf` | A gzipped vector tile (MVT); `204` when empty, `404` outside the zoom range |
| `/style.json` | A MapLibre style that uses this server |
| `/tilejson.json` | TileJSON 3.0 metadata |
| `/fonts/{fontstack}/{range}.pbf` | Glyphs for the style: Noto Sans, Latin only ([OFL](../crates/cm93-charts-server/fonts/OFL.txt)) |
| `/healthz`, `/readyz` | Liveness and readiness |

Any website may fetch the tiles (CORS is open), and there is no login. Keep the
server on your own network.

## SignalK over HTTPS

The browser then blocks plain HTTP tiles. In the chart provider's settings, turn
**Proxy through signalk server** on and **Cache proxied tiles** off.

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

Objects also get an `RCID` and `LNAM`, without which Freeboard-SK shows no details when
you tap them. These are made up from the chart file and the object's place in it.

## Limits of Freeboard-SK

Freeboard-SK does not draw area fill patterns, draws complex lines as plain
dashes, and rounds soundings to whole metres until about zoom 15 (2.6 m reads 3).
