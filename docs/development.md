# Development

| Crate | Does |
|-------|------|
| `cm93-decode` | Finds and reads CM93 files, tolerating damaged ones |
| `cm93-normalize` | Turns them into geographic features; `opencpn` holds the S-57 translation |
| `cm93-tile` | Cuts features into vector tiles; `chart` combines the scales |
| `cm93-mbtiles` | Writes MBTiles files |
| `cm93-server` | The tile server |
| `cm93-cli` | The `cm93` command |

Developed on Rust 1.96. After changing the code, run `make build`: `make serve`
does not rebuild an existing binary.

```bash
make check    # formatting, clippy and all tests
make help     # every target
```

To avoid giving `CHARTS=` each time, link your charts once. Every target then uses
`./charts`:

```bash
make charts CM93_DIR=/path/to/cm93
```

Tests on real charts use the same directory, and are skipped without it. CM93 data is
proprietary, so it must not be committed. CI uses the [demo chart](../demo/README.md)
only.

## Known problems

- The cell cache is limited by the number of cells, not by memory, and finished
  tiles are not cached.
- Compressed (`.xz`) cells and cells with lowercase extensions are ignored.
