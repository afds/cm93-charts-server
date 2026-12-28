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
