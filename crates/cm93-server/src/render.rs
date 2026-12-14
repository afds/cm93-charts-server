//! On-demand tile rendering.
//!
//! Inverts the batch pipeline for the server: given a tile coordinate, find the
//! overlapping cells (via the [`CellIndex`]), decode+normalize each (with a
//! simple bounded cache), and render just that one tile. The result is the
//! gzipped MVT payload, using the same `cm93-tile` code path as the batch CLI.
//!
//! NOTE on semantics: the server *merges* features from every overlapping cell
//! into one tile (design §7.1), whereas the batch CLI tiles each cell
//! independently into MBTiles with last-write-wins per coordinate. The two
//! therefore agree byte-for-byte only where a single cell covers the tile;
//! where cells overlap, the server's merged tile is the richer (and arguably
//! more correct) result. The parity test compares on single-cell coverage.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_normalize::{FeatureNormalizer, NormalizedFeature};
use cm93_tile::{TileCoordinate, TileOptions, encode_tile, feature_touches_tile, tile_bounds};
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::index::CellIndex;

/// A bounded cache of normalized features per cell path, evicting the oldest
/// inserted cell when full. Keyed by cell path.
// shortcut: FIFO by cell count, not LRU by bytes; upgrade if dense cells blow
// the RAM budget or hot cells get evicted while panning (design §9.1).
pub struct CellCache {
    inner: Mutex<CacheInner>,
    capacity: usize,
}

#[derive(Default)]
struct CacheInner {
    map: HashMap<PathBuf, Arc<Vec<NormalizedFeature>>>,
    order: VecDeque<PathBuf>,
}

impl CellCache {
    pub fn new(capacity: usize) -> Self {
        CellCache {
            inner: Mutex::default(),
            capacity: capacity.max(1),
        }
    }

    /// Get the normalized features for a cell, decoding+normalizing on miss.
    fn get_or_load(&self, path: &PathBuf, dict: &Dictionary) -> Arc<Vec<NormalizedFeature>> {
        if let Some(hit) = self.inner.lock().unwrap().map.get(path).cloned() {
            return hit;
        }

        // Decode + normalize outside the lock.
        // Failures are cached as empty, so each is logged once per cache life.
        let features = match load_cell(path) {
            Ok(CellLoad::Complete(c)) => FeatureNormalizer::new().normalize(&c, dict).features,
            Ok(CellLoad::Truncated { cell: c, reason }) => {
                eprintln!(
                    "warning: {} truncated ({reason:?}); using partial cell",
                    path.display()
                );
                FeatureNormalizer::new().normalize(&c, dict).features
            }
            Err(e) => {
                eprintln!(
                    "warning: {} failed to load: {e}; drawing nothing for it",
                    path.display()
                );
                Vec::new()
            }
        };
        let arc = Arc::new(features);

        // Another request may have loaded the same cell meanwhile; keep the
        // first copy. The double-decode window is acceptable (design §10.3).
        let mut inner = self.inner.lock().unwrap();
        if let Some(existing) = inner.map.get(path) {
            return existing.clone();
        }
        if inner.map.len() >= self.capacity
            && let Some(oldest) = inner.order.pop_front()
        {
            inner.map.remove(&oldest);
        }
        inner.order.push_back(path.clone());
        inner.map.insert(path.clone(), arc.clone());
        arc
    }
}

/// Everything needed to render tiles, shared across requests.
pub struct RenderContext {
    pub index: CellIndex,
    pub dictionary: Dictionary,
    pub cell_cache: CellCache,
    pub options: TileOptions,
}

/// Render a single tile to uncompressed MVT bytes, or `None` if empty (no
/// overlapping cells, or no features bin to this tile).
///
/// `encode_tile` itself does not bin, so feeding it every feature would place
/// off-tile geometry. Features are selected with [`feature_touches_tile`] — the
/// binner's coverage rule for one tile, minus its `max_tiles_per_feature`
/// guardrail, which would otherwise drop large polygons (land, depth areas) at
/// high zoom.
pub fn render_tile_pbf(ctx: &RenderContext, z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    let coordinate = TileCoordinate { z, x, y };
    let bounds = tile_bounds(&coordinate);

    // Pick a single scale band for this zoom. CM93 ships overlapping coverage at
    // multiple bands; merging them double-draws geometry, and choosing the band
    // *per tile by content* makes neighbouring tiles disagree (one tile renders
    // band G, the next falls back to E), so the same coastline is generalized
    // differently on each side and the tiles visibly misalign at their shared
    // edge. To stay spatially coherent we use the zoom's preferred band
    // everywhere, falling back to a coarser band only where the preferred band
    // has *no cell at all* over the tile (a region-level property, uniform for
    // neighbours, so it does not introduce seams).
    let band_groups = ctx.index.candidate_bands(&bounds, z);
    if band_groups.is_empty() {
        return None;
    }
    let cells = &band_groups[0];

    // Keep only the features on this tile, numbered by their position in the
    // cells' concatenated feature lists (the merged batch input), since that
    // index becomes the MVT feature id.
    let loaded: Vec<_> = cells
        .iter()
        .map(|entry| ctx.cell_cache.get_or_load(&entry.path, &ctx.dictionary))
        .collect();
    let features: Vec<(usize, &NormalizedFeature)> = loaded
        .iter()
        .flat_map(|cell| cell.iter())
        .enumerate()
        .filter(|(_, f)| feature_touches_tile(f, &coordinate))
        .collect();

    // A band can geographically cover a tile while contributing only CM93
    // meta/internal objects (class names `M_*`, `_*`, `$*`) there — a coverage
    // hole. Such a tile has nothing the style draws; emit it as empty (handler
    // returns 204) so the client shows the background water rather than a
    // degenerate, near-blank tile. This is a per-tile *visibility* decision, not
    // a per-tile *band* decision, so it introduces no cross-tile seams.
    let has_real_content = features.iter().any(|(_, f)| {
        let name = &f.class_name;
        !name.is_empty()
            && !name.starts_with("M_")
            && !name.starts_with('_')
            && !name.starts_with('$')
    });
    if !has_real_content {
        return None;
    }

    encode_tile(coordinate, features, &ctx.options, |_| {}).map(|r| r.tile.to_bytes())
}

/// Render a single tile to gzipped MVT bytes, or `None` if the tile is empty.
pub fn render_tile(ctx: &RenderContext, z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    render_tile_pbf(ctx, z, x, y).map(|pbf| gzip(&pbf))
}

fn gzip(payload: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(payload).expect("gzip write");
    encoder.finish().expect("gzip finish")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_evicts_oldest_cell_only() {
        let cache = CellCache::new(2);
        let dict = Dictionary::default();
        // Missing files load as empty feature lists, which is enough here.
        let [a, b, c] = ["a.A", "b.A", "c.A"].map(PathBuf::from);
        let first_a = cache.get_or_load(&a, &dict);
        cache.get_or_load(&b, &dict);
        cache.get_or_load(&c, &dict); // evicts a, keeps b
        let inner = cache.inner.lock().unwrap();
        assert!(!inner.map.contains_key(&a));
        assert!(inner.map.contains_key(&b) && inner.map.contains_key(&c));
        assert_eq!(inner.order.len(), 2);
        drop(inner);
        assert!(!Arc::ptr_eq(&first_a, &cache.get_or_load(&a, &dict)));
    }
}
