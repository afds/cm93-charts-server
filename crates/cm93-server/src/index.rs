//! Spatial index over CM93 cells.
//!
//! Builds an `rstar` R-tree keyed on each cell's WGS84 bounding box (read from
//! its header) so a tile request can find the cells that overlap it without
//! scanning every file. The server inverts the batch pipeline: instead of
//! "for this cell, which tiles", it asks "for this tile, which cells".

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::PathBuf;

use cm93_decode::load_bounds;
use cm93_tile::GeoBounds;
use rstar::{AABB, RTree, RTreeObject};

/// CM93 scale bands from coarse to fine. `Z` is the world overview; `A`–`G`
/// increase in detail (decrease in cell size).
const BANDS_COARSE_TO_FINE: [char; 8] = ['Z', 'A', 'B', 'C', 'D', 'E', 'F', 'G'];

/// The largest shift `--detail` can ask for either way, as in OpenCPN
/// (`CM93_ZOOM_FACTOR_MAX_RANGE`).
pub const DETAIL_MAX: i32 = 5;

/// The chart scale from which a band is no longer used, finest band first
/// (OpenCPN's `scale_breaks`). Smaller scales take `Z`.
const SCALE_BREAKS: [(f64, char); 7] = [
    (5_000.0, 'G'),
    (15_000.0, 'F'),
    (40_000.0, 'E'),
    (150_000.0, 'D'),
    (300_000.0, 'C'),
    (1_000_000.0, 'B'),
    (5_000_000.0, 'A'),
];

/// The scale band(s) to use for a Web Mercator `zoom`, most-preferred first.
///
/// The first entry is the band OpenCPN shows at that zoom's scale (for
/// 256-pixel tiles at about 55° latitude) with its CM93 detail slider at
/// `detail`; the rest are progressively coarser fallbacks. It does not depend on
/// the place, so that neighbouring tiles always agree.
fn band_preference(zoom: u32, detail: i32) -> Vec<char> {
    // Metres per pixel, by OpenCPN's 3000 pixels to the metre.
    let equator = 156_543.033_928;
    let scale = 3000.0 * equator * 55f64.to_radians().cos() / 2f64.powi(zoom as i32);
    // `cm93compchart::GetCMScaleFromVP`
    let adjusted = scale * 0.6f64.powf(f64::from(detail) * scale.powf(-0.05));

    let preferred = SCALE_BREAKS
        .iter()
        .find(|(limit, _)| adjusted < *limit)
        .map_or('Z', |&(_, band)| band);
    // preferred, then everything coarser than it (fine→ nothing finer as fallback).
    let idx = BANDS_COARSE_TO_FINE
        .iter()
        .position(|&b| b == preferred)
        .unwrap_or(0);
    BANDS_COARSE_TO_FINE[..=idx].iter().rev().copied().collect()
}

/// A cell on disk.
#[derive(Debug, Clone)]
pub struct CellEntry {
    /// The cell's files. More than one when the dataset holds several editions
    /// of the cell (the same file name in different directories).
    pub editions: Vec<PathBuf>,
    /// CM93 scale-band letter (the file extension, e.g. `'C'`), or `'?'` if
    /// unknown. Bands run coarse→fine: Z (overview) < A < B < … < G (harbour).
    pub band: char,
}

/// A cell's box in the R-tree. A cell crossing the antimeridian has two.
struct CellBox {
    envelope: AABB<[f64; 2]>,
    /// Index into [`CellIndex::cells`].
    cell: usize,
}

impl RTreeObject for CellBox {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        self.envelope
    }
}

/// An R-tree of CM93 cells, queryable by geographic bounds.
pub struct CellIndex {
    tree: RTree<CellBox>,
    cells: Vec<CellEntry>,
}

impl CellIndex {
    /// Build the index by reading each cell's header for its bounds. Cells whose
    /// header fails to read are skipped. `paths` typically comes from cell discovery.
    pub fn build(paths: &[PathBuf]) -> Self {
        let mut by_name: BTreeMap<&OsStr, Vec<&PathBuf>> = BTreeMap::new();
        for path in paths {
            by_name
                .entry(path.file_name().unwrap_or_default())
                .or_default()
                .push(path);
        }

        let mut boxes = Vec::with_capacity(by_name.len());
        let mut cells = Vec::with_capacity(by_name.len());
        for editions in by_name.into_values() {
            let mut bounds = None;
            let mut readable = Vec::with_capacity(editions.len());
            for path in editions {
                match load_bounds(path) {
                    Ok(b) => {
                        bounds.get_or_insert(b);
                        readable.push(path.clone());
                    }
                    Err(e) => eprintln!("warning: skipping {}: {e}", path.display()),
                }
            }
            let Some([west, south, east, north]) = bounds else {
                continue;
            };
            let band = readable[0]
                .extension()
                .and_then(|e| e.to_str())
                .and_then(|e| e.chars().next())
                .unwrap_or('?');

            // A cell crossing the antimeridian ends west of where it starts.
            let spans = if west <= east {
                vec![(west, east)]
            } else {
                vec![(west, 180.0), (-180.0, east)]
            };
            for (west, east) in spans {
                boxes.push(CellBox {
                    envelope: AABB::from_corners([west, south], [east, north]),
                    cell: cells.len(),
                });
            }
            cells.push(CellEntry {
                editions: readable,
                band,
            });
        }
        CellIndex {
            tree: RTree::bulk_load(boxes),
            cells,
        }
    }

    /// Cells whose bounds intersect `bounds`, each once.
    pub fn cells_overlapping(&self, bounds: &GeoBounds) -> Vec<&CellEntry> {
        let envelope = AABB::from_corners([bounds.west, bounds.south], [bounds.east, bounds.north]);
        let mut found: Vec<usize> = self
            .tree
            .locate_in_envelope_intersecting(envelope)
            .map(|b| b.cell)
            .collect();
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|i| &self.cells[i]).collect()
    }

    /// The cells for one tile at `zoom`, grouped by scale band from the
    /// best-suited one to the coarsest. Bands without a cell here are omitted.
    ///
    /// A cell's box says little about what it charts: most of a harbour cell is
    /// usually empty. The renderer therefore fills the tile from the first group
    /// and takes the later ones where the tile is still uncharted. `detail` picks
    /// finer (positive) or coarser bands than usual.
    pub fn candidate_bands(
        &self,
        bounds: &GeoBounds,
        zoom: u32,
        detail: i32,
    ) -> Vec<Vec<&CellEntry>> {
        let all = self.cells_overlapping(bounds);
        if all.is_empty() {
            return Vec::new();
        }
        let mut groups = Vec::new();
        for band in band_preference(zoom, detail) {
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
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_band_matches_zoom_tier() {
        let bands: String = (4..=17).map(|z| band_preference(z, 0)[0]).collect();
        assert_eq!(bands, "ZZAAABCDDEEFGG");
    }

    #[test]
    fn detail_shifts_the_bands_as_the_opencpn_slider_does() {
        let bands =
            |detail| -> String { (4..=17).map(|z| band_preference(z, detail)[0]).collect() };
        assert_eq!(bands(3), "ZAAABCDDEFFGGG");
        assert_eq!(bands(-3), "ZZZAAABBCDDEFF");
    }

    #[test]
    fn fallbacks_are_progressively_coarser() {
        // z13 prefers E, then falls back D, C, B, A, Z (fine→coarse), never finer.
        assert_eq!(band_preference(13, 0), vec!['E', 'D', 'C', 'B', 'A', 'Z']);
        // z0 only has Z.
        assert_eq!(band_preference(0, 0), vec!['Z']);
        // The finest tier still lists every coarser band as fallback.
        assert_eq!(
            band_preference(16, 0),
            vec!['G', 'F', 'E', 'D', 'C', 'B', 'A', 'Z']
        );
    }

    /// Write cell headers with the given bounds and index them.
    fn index_of(name: &str, cells: &[(&str, [f64; 4])]) -> CellIndex {
        let dir = std::env::temp_dir().join(format!("cm93-index-{name}-{}", std::process::id()));
        let mut paths = Vec::new();
        for (file, bounds) in cells {
            // Prolog (word + two table lengths summing to the size), then bounds.
            let mut bytes = Vec::from(42u16.to_le_bytes());
            bytes.extend([0; 8]);
            bytes.extend(bounds.iter().flat_map(|b| b.to_le_bytes()));
            cm93_decode::xor::encode_buffer(&mut bytes);
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            paths.push(path);
        }
        let index = CellIndex::build(&paths);
        std::fs::remove_dir_all(&dir).unwrap();
        index
    }

    fn cells_at(index: &CellIndex, lon: f64) -> usize {
        let bounds = GeoBounds {
            west: lon,
            south: -18.0,
            east: lon + 0.1,
            north: -17.9,
        };
        index.cells_overlapping(&bounds).len()
    }

    #[test]
    fn antimeridian_cell_covers_both_sides_and_nothing_else() {
        let index = index_of("dateline", &[("a.C", [176.0, -20.0, -178.0, -16.0])]);
        assert_eq!(cells_at(&index, 177.0), 1);
        assert_eq!(cells_at(&index, -179.0), 1);
        assert_eq!(cells_at(&index, 0.0), 0);
        assert_eq!(cells_at(&index, -170.0), 0);
        assert_eq!(index.len(), 1);
    }

    #[test]
    fn editions_of_one_cell_are_one_entry() {
        let bounds = [10.0, -20.0, 14.0, -16.0];
        let index = index_of("editions", &[("a.C", bounds), ("copy/a.C", bounds)]);
        assert_eq!(index.len(), 1);
        assert_eq!(cells_at(&index, 12.0), 1);
        assert_eq!(index.cells[0].editions.len(), 2);
    }
}
