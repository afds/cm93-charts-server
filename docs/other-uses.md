# Other uses

## QGIS and MapLibre

Give the client the style's address, `http://<host>:8080/style.json`. It shades
water by depth and shows land, coastlines, depth contours, soundings in metres,
rocks, wrecks, buoys, beacons and lights. It is simpler than what Freeboard-SK
draws.

## MBTiles files

```bash
cm93 tile <charts> --mbtiles out.mbtiles --zoom 6-14
cm93 inspect <charts> --format text    # or json: what a dataset contains
```

Or `make tile OUT=out.mbtiles ZOOM=6-14` and `make inspect`.

**For Freeboard-SK, use the server.** The MBTiles output is an older format: its
layers do not use S-57 names, most soundings are missing and the rest have no
depth, and overlapping scales overwrite each other instead of being combined.

## S-101 charts

```bash
cm93 s101 <charts> --out <directory>
cm93 s101 <charts> --out <directory> --bounds 24,59,26,60   # west,south,east,north
```

Or `make s101 OUT=<directory>`. This converts the charts to S-101, the IHO's
successor to S-57, as an exchange set (`S100_ROOT`). To see it in Freeboard-SK, put
the directory in the chart folder of
[signalk-charts-provider-simple](https://github.com/dirkwa/signalk-charts-provider-simple).
Freeboard-SK then draws it by the IHO's own rules.

The full 2015 dataset (1.9 GB) becomes 21,949 cells of 7.3 GB. That took 2¼ minutes
on a four-core desktop, and 270 MB of memory.

What to know:

- **Not for navigation.** The result is not an ENC: it is unsigned, and what CM93
  does not tell is marked unknown. It is under the same licence as the charts it
  comes from.
- A view takes a few seconds to draw, several times longer than with the server's
  tiles, because the browser works out how each cell is drawn.
- Freeboard-SK's S-101 support is young. Version 3.6.2 stops drawing after 22 cells
  (`@dirkwa/s-100` 1.7.0 fixes it), and paints cells in the order they load, so a
  coarse chart can hide the depths of a detailed one.
- About 1% of the objects are left out, mostly lines and areas CM93 uses for drawing
  only. The command lists them.
- Four overview cells cross the antimeridian and are not split.
