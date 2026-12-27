# Blank areas and depth soundings

Status: built 2026-12-27 with the proposed picks. Checked in
QGIS 4.4 and MapLibre 5. Left to check: depths against OpenCPN.

Layers were renamed to S-57 classes afterwards (`depth_areas` is now `DEPARE`).

The assumption under approach C was checked first and holds. CM93 names its
coverage outlines `_m_sor`, not `M_COVR`. In sampled cells of every band the land
and water areas never leave that outline and fill 94-100% of it. The rest is
mostly ice and unsurveyed water, which coarser bands now fill.

## Intent

The server's charts show far less than OpenCPN for the same data. Two gaps lose
information a sailor relies on, so they come first. Later steps (agreed order):
missing style layers, then names and symbols, then display options on the
`style.json` URL.

## What was observed (Tallinn Bay, cm93_2015)

- **Blank tiles.** 22 of 30 tiles at z13 are empty. The renderer uses one scale
  band per tile. The preferred band (F) has a cell whose bounds overlap, but it
  holds only 1-2 features there, while bands E to Z hold depth areas and land.
  The client shows deep-water background.
- **No coverage outlines to rely on.** In the three blank tiles inspected, no
  band has an `M_COVR` polygon touching the tile.
- **Soundings.** One `SOUNDG` feature holds a whole group of points (10,550 in
  the band G cell). The normalizer keeps the first point only, and no depth
  value reaches the tile.

## Goals

- No tile area is blank where any coarser band charts it.
- Every sounding is in the tiles with its depth in metres.
- Depth numbers are visible in QGIS and MapLibre.

## Non-goals

Other missing layers, symbols, names, display options, S-52 conformance.

## Anti-goals

- Coarse-band land drawn over fine-band water, or the reverse.
- A style that stops loading in MapLibre.
- A change to the batch CLI's output (it is byte-matched to the C++).

## Approaches: blank areas

| | What | Trade-off |
|---|---|---|
| A. Per-tile fallback | If the preferred band draws nothing, use the next coarser one | Small. A partly charted tile stays partly blank, and neighbouring tiles can visibly disagree |
| B. Stack all bands | Send every band, coarse first | Small. The style draws by layer, not band, so coarse land paints over fine water. Rejected |
| **C. Quilting (proposed)** | Fill from the finest band, then add coarser features only in the area still uncovered | Fills partial tiles and keeps one answer per place. Needs polygon clipping, costs render time |

C treats a band's covered area as the union of its area objects that make up
land and water (`DEPARE`, `DRGARE`, `LNDARE` and similar). **Unverified
assumption:** these cover what the band charts. Check it first. If it fails,
come back before building. A polygon-clipping library (such as `geo`) is the
builder's choice.

Point and line features from a coarser band are kept only in uncovered area.

## Approaches: soundings

| | What | Trade-off |
|---|---|---|
| **A. Expand in the server (proposed)** | An option in the normalizer, on for the server only, emits one point per sounding with a `DEPTH` attribute | CLI output and C++ parity unchanged. Server and CLI tiles differ for soundings |
| B. Expand everywhere | Same, always on | One behaviour, but breaks byte parity with the C++ |

## Showing the numbers

A MapLibre style with text needs a `glyphs` URL, or it fails to load.
**Proposed:** serve glyphs for one openly licensed font (digits and Latin) at
`/fonts/{fontstack}/{range}.pbf` and add a soundings label layer. The names step
reuses it. The alternative is to ship only the data now and leave the numbers
invisible until that step.

Where labels collide, shallower depths win (`symbol-sort-key`). Zoomed-out views
therefore show a subset.

## Testing

- The tile z13/4656/2400 is empty today and must contain depth areas.
- No coarser-band polygon overlaps finer-band covered area (synthetic cells).
- A sounding group of N points yields N features with the right `DEPTH`.
- Spot-check depths against OpenCPN in Tallinn Bay, including drying heights.
- The CLI's output is unchanged. (The server also cuts geometry at the tile edge
  now, so its parity test compares features drawn, not bytes.)
- Render in QGIS, and in MapLibre to confirm the style loads.

## Left to the builder

Clipping library, where quilting lives, label size and colour.
