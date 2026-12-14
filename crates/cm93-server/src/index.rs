//! Spatial index over CM93 cells.
//!
//! Builds an `rstar` R-tree keyed on each cell's WGS84 bounding box (read from
//! its header) so a tile request can find the cells that overlap it without
//! scanning every file. The server inverts the batch pipeline: instead of
//! "for this cell, which tiles", it asks "for this tile, which cells".

use std::path::{Path, PathBuf};

use cm93_decode::{CellLoad, load_cell};
use cm93_tile::GeoBounds;
use rstar::{AABB, RTree, RTreeObject};

/// CM93 scale bands from coarse to fine. `Z` is the world overview; `A`–`G`
/// increase in detail (decrease in cell size).
const BANDS_COARSE_TO_FINE: [char; 8] = ['Z', 'A', 'B', 'C', 'D', 'E', 'F', 'G'];

/// The scale band(s) to use for a Web Mercator `zoom`, most-preferred first.
///
/// The first entry is the band whose nominal scale best fits the zoom; the rest
/// are progressively coarser fallbacks (so a tile with no fine-band coverage
/// still draws from a coarser band rather than going blank). Measured cell
/// spans: Z 40°, A 20°, B 10°, C 4°, D 1°, E 0.33°, F 0.33°, G 0.33°.
fn band_preference(zoom: u32) -> Vec<char> {
    let preferred = match zoom {
        0..=2 => 'Z',
        3..=4 => 'A',
        5..=6 => 'B',
        7..=8 => 'C',
        9..=10 => 'D',
        11..=12 => 'E',
        13 => 'F',
        _ => 'G',
    };
    // preferred, then everything coarser than it (fine→ nothing finer as fallback).
    let idx = BANDS_COARSE_TO_FINE
        .iter()
        .position(|&b| b == preferred)
        .unwrap_or(0);
    BANDS_COARSE_TO_FINE[..=idx].iter().rev().copied().collect()
}

/// A cell and its geographic bounds, indexed by the R-tree.
#[derive(Debug, Clone)]
pub struct CellEntry {
    pub path: PathBuf,
    /// CM93 scale-band letter (the file extension, e.g. `'C'`), or `'?'` if
    /// unknown. Bands run coarse→fine: Z (overview) < A < B < … < G (harbour).
    pub band: char,
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl RTreeObject for CellEntry {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        AABB::from_corners([self.west, self.south], [self.east, self.north])
    }
}

/// An R-tree of CM93 cells, queryable by geographic bounds.
pub struct CellIndex {
    tree: RTree<CellEntry>,
    count: usize,
}

impl CellIndex {
    /// Build the index by reading each cell's header for its bounds. Cells that
    /// fail to load are skipped. `paths` typically comes from cell discovery.
    pub fn build(paths: &[PathBuf]) -> Self {
        let mut entries = Vec::with_capacity(paths.len());
        for path in paths {
            // Only the header is needed, but loading the whole cell is simple
            // and the index is built once at startup.
            let cell = match load_cell(path) {
                Ok(CellLoad::Complete(c)) | Ok(CellLoad::Truncated { cell: c, .. }) => c,
                Err(e) => {
                    eprintln!("warning: skipping {}: {e}", path.display());
                    continue;
                }
            };
            let h = &cell.header;
            let band = path
                .extension()
                .and_then(|e| e.to_str())
                .and_then(|e| e.chars().next())
                .unwrap_or('?');
            entries.push(CellEntry {
                path: path.clone(),
                band,
                west: h.lon_min,
                south: h.lat_min,
                east: h.lon_max,
                north: h.lat_max,
            });
        }
        let count = entries.len();
        CellIndex {
            tree: RTree::bulk_load(entries),
            count,
        }
    }

    /// Cells whose bounds intersect `bounds`.
    pub fn cells_overlapping(&self, bounds: &GeoBounds) -> Vec<&CellEntry> {
        let envelope = AABB::from_corners([bounds.west, bounds.south], [bounds.east, bounds.north]);
        self.tree
            .locate_in_envelope_intersecting(envelope)
            .collect()
    }

    /// Candidate cell groups for rendering one tile at `zoom`, ordered from the
    /// most-preferred (finest suitable) scale band to the coarsest fallback.
    /// Each group holds the overlapping cells of one band; bands with no
    /// overlapping cell are omitted, so `groups[0]` is the finest band that has
    /// *any* coverage over the tile.
    ///
    /// CM93 ships overlapping coverage at multiple scale bands (Z/A/B/…/G,
    /// coarse→fine). Merging them all draws every coastline and sounding two or
    /// three times at slightly different fidelity, so a tile must use a single
    /// band. The renderer takes `groups[0]`. Falling back only when a band is
    /// *entirely absent* (rather than per-tile by content) keeps the chosen band
    /// uniform across neighbouring tiles — choosing per content makes adjacent
    /// tiles disagree and visibly misalign at their shared edge.
    pub fn candidate_bands(&self, bounds: &GeoBounds, zoom: u32) -> Vec<Vec<&CellEntry>> {
        let all = self.cells_overlapping(bounds);
        if all.is_empty() {
            return Vec::new();
        }
        let mut groups = Vec::new();
        for band in band_preference(zoom) {
            let matched: Vec<&CellEntry> = all.iter().copied().filter(|c| c.band == band).collect();
            if !matched.is_empty() {
                groups.push(matched);
            }
        }
        if groups.is_empty() {
            // Only exotic band letters overlapped; offer them as a single group.
            groups.push(all);
        }
        groups
    }

    /// Number of indexed cells.
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// Discover CM93 cell files under `root` (single uppercase scale-band
/// extensions `.A`..=`.Z`). A trimmed copy of the CLI discovery, kept here so
/// the server crate doesn't depend on the CLI binary.
pub fn discover_cells(root: &Path) -> Vec<PathBuf> {
    let mut cells = Vec::new();
    if root.is_file() {
        cells.push(root.to_path_buf());
        return cells;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(ft) if ft.is_dir() => stack.push(path),
                Ok(ft) if ft.is_file() => {
                    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                        let b = ext.as_bytes();
                        if b.len() == 1 && b[0].is_ascii_uppercase() {
                            cells.push(path);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    cells.sort();
    cells
}

#[cfg(test)]
mod tests {
    use super::band_preference;

    #[test]
    fn preferred_band_matches_zoom_tier() {
        assert_eq!(band_preference(0)[0], 'Z');
        assert_eq!(band_preference(4)[0], 'A');
        assert_eq!(band_preference(6)[0], 'B');
        assert_eq!(band_preference(8)[0], 'C');
        assert_eq!(band_preference(10)[0], 'D');
        assert_eq!(band_preference(12)[0], 'E');
        assert_eq!(band_preference(13)[0], 'F');
        assert_eq!(band_preference(16)[0], 'G');
    }

    #[test]
    fn fallbacks_are_progressively_coarser() {
        // z12 prefers E, then falls back D, C, B, A, Z (fine→coarse), never finer.
        assert_eq!(band_preference(12), vec!['E', 'D', 'C', 'B', 'A', 'Z']);
        // z0 only has Z.
        assert_eq!(band_preference(0), vec!['Z']);
        // The finest tier still lists every coarser band as fallback.
        assert_eq!(
            band_preference(16),
            vec!['G', 'F', 'E', 'D', 'C', 'B', 'A', 'Z']
        );
    }
}
