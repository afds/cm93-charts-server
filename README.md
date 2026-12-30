# cm93-charts-server

Serves CM93 v2 vector charts as XYZ tiles to [SignalK](https://signalk.org) and
[Freeboard-SK](https://github.com/SignalK/freeboard-sk).

It reads the CM93 files directly and makes each tile when it is asked for, so
there is nothing to convert first. Freeboard-SK draws the tiles with its own
nautical symbols.

![Approaches to Narragansett Bay in Freeboard-SK](docs/images/approaches.webp)

| Newport | Newport Harbor |
|---|---|
| ![Newport](docs/images/newport.webp) | ![Newport Harbor](docs/images/harbour.webp) |

The pictures show the [demo chart](demo/README.md), made from NOAA charts.

> [!WARNING]
> Not for navigation. The charts may be out of date, and the drawing has not
> been fully checked against OpenCPN.

## Install

You need your own CM93 v2 charts: the directory that contains `CM93OBJ.DIC`.

Download the package from [Releases](https://github.com/afds/cm93-charts-server/releases):
`arm64` for a Raspberry Pi, `amd64` for a PC. It needs 64-bit Raspberry Pi OS 12,
Ubuntu 22.04, or newer.

```bash
sudo apt install ./cm93-charts-server_*.deb
sudo nano /etc/default/cm93-charts-server   # set CM93_CHARTS=/path/to/cm93
sudo systemctl restart cm93-charts-server   # http://<host>:8080, also after a reboot
```

If the charts are in your home directory, the service also needs
[permission to read them](docs/server.md#as-a-service).

## Run from source

With a Rust toolchain:

```bash
make build
make serve CHARTS=/path/to/cm93   # http://0.0.0.0:8080
```

No charts at hand? Try `make serve CHARTS=demo`.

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

If SignalK uses HTTPS, see [Server](docs/server.md#signalk-over-https).

**Something missing?** Soundings and other optional features appear only when
ticked under **Settings → Map → Vector Charts → Layers**.

## More

- [Server](docs/server.md): options, routes and how chart scales are chosen
- [Other uses](docs/other-uses.md): QGIS, MapLibre, MBTiles files and conversion to S-101
- [Development](docs/development.md): code layout, tests and known problems

## Credits

CM93 support builds on [OpenCPN](https://github.com/OpenCPN/OpenCPN). The table that
decodes CM93 files comes from its `cm93.cpp`, and the choice of chart scales and the
translation to S-57 follow it. The conversion to S-101 follows the IHO's S-65 and S-101
feature catalogue.

Licensed under [Apache-2.0](LICENSE).
