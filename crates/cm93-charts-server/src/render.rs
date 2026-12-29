//! On-demand tile rendering.
//!
//! Given a tile coordinate, find the overlapping cells (via the [`CellIndex`]),
//! decode and project each (with a simple bounded cache), and render just that
//! tile. The result is the gzipped MVT payload.
//!
//! NOTE: tiles differ from the batch CLI's. The server follows OpenCPN
//! ([`FeatureNormalizer::opencpn`]), cuts geometry at the tile edge and combines scale
//! bands ([`encode_chart_tile`]).

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_normalize::{Attribute, AttributeValue, FeatureNormalizer, NormalizedFeature};
use cm93_tile::{ChartFeature, TileCoordinate, encode_chart_tile, tile_bounds};
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::index::{CellEntry, CellIndex};

/// A bounded cache of projected features per cell, evicting the oldest inserted
/// cell when full. Keyed by the cell's first path.
// shortcut: FIFO by cell count, not LRU by bytes; upgrade if dense cells blow
// the RAM budget or hot cells get evicted while panning (design §9.1).
pub struct CellCache {
    inner: Mutex<CacheInner>,
    capacity: usize,
}

#[derive(Default)]
struct CacheInner {
    map: HashMap<PathBuf, Arc<Vec<ChartFeature>>>,
    order: VecDeque<PathBuf>,
}

impl CellCache {
    pub fn new(capacity: usize) -> Self {
        CellCache {
            inner: Mutex::default(),
            capacity: capacity.max(1),
        }
    }

    /// Get the features of a cell's newest edition, loading them on a miss.
    fn get_or_load(&self, cell: &CellEntry, dict: &Dictionary) -> Arc<Vec<ChartFeature>> {
        let key = &cell.editions[0];
        if let Some(hit) = self.inner.lock().unwrap().map.get(key).cloned() {
            return hit;
        }

        // Load outside the lock.
        // Failures are cached as empty, so each is logged once per cache life.
        let cell_name = key.file_name().unwrap_or_default().to_string_lossy();
        let features: Vec<ChartFeature> = newest_edition(&cell.editions, dict)
            .into_iter()
            .enumerate()
            .map(|(index, feature)| with_id(feature, &cell_name, index))
            .filter_map(ChartFeature::new)
            .collect();
        let arc = Arc::new(features);

        // Another request may have loaded the same cell meanwhile; keep the
        // first copy. The double-decode window is acceptable (design §10.3).
        let mut inner = self.inner.lock().unwrap();
        if let Some(existing) = inner.map.get(key) {
            return existing.clone();
        }
        if inner.map.len() >= self.capacity
            && let Some(oldest) = inner.order.pop_front()
        {
            inner.map.remove(&oldest);
        }
        inner.order.push_back(key.clone());
        inner.map.insert(key.clone(), arc.clone());
        arc
    }
}

/// Classes with very many objects, which nobody taps for details.
const WITHOUT_ID: [&str; 6] = ["SOUNDG", "DEPARE", "DEPCNT", "DRGARE", "COALNE", "LNDARE"];

/// Whether objects of `class` carry an `RCID` and `LNAM`.
pub(crate) fn has_id(class: &str) -> bool {
    !WITHOUT_ID.contains(&class)
}

/// Add the identifiers S-57 objects have and CM93 ones lack. Freeboard-SK shows
/// details only for objects with an `RCID`, and tells them apart by `LNAM`.
fn with_id(mut feature: NormalizedFeature, cell_name: &str, index: usize) -> NormalizedFeature {
    if has_id(&feature.class_name) {
        let number = index + 1;
        let mut add = |key: &str, value| {
            feature.attributes.push(Attribute {
                key: key.to_string(),
                value,
            })
        };
        add("RCID", AttributeValue::Integer(number as i64));
        add(
            "LNAM",
            AttributeValue::String(format!("{cell_name}.{number}")),
        );
    }
    feature
}

/// Decode and normalize one cell file. A damaged cell yields what is readable.
fn load_features(path: &Path, dict: &Dictionary) -> Vec<NormalizedFeature> {
    let cell = match load_cell(path) {
        Ok(CellLoad::Complete(cell)) => cell,
        Ok(CellLoad::Truncated { cell, reason }) => {
            eprintln!(
                "warning: {} truncated ({reason:?}); using partial cell",
                path.display()
            );
            cell
        }
        Err(e) => {
            eprintln!(
                "warning: {} failed to load: {e}; drawing nothing for it",
                path.display()
            );
            return Vec::new();
        }
    };
    FeatureNormalizer::opencpn().normalize(&cell, dict).features
}

/// The features of the most recently dated edition; the first one on a tie.
fn newest_edition(editions: &[PathBuf], dict: &Dictionary) -> Vec<NormalizedFeature> {
    let mut loaded = editions.iter().map(|path| load_features(path, dict));
    let first = loaded.next().unwrap_or_default();
    loaded.fold(first, |best, other| {
        if edition_date(&other) > edition_date(&best) {
            other
        } else {
            best
        }
    })
}

/// The latest date (`YYYYMMDD`) at which a cell's data was updated or recorded.
fn edition_date(features: &[NormalizedFeature]) -> Option<&str> {
    features
        .iter()
        .flat_map(|f| &f.attributes)
        .filter(|a| matches!(a.key.as_str(), "NMDATE" | "CPDATE" | "RECDAT"))
        .filter_map(|a| match &a.value {
            AttributeValue::String(date) if date.len() == 8 => Some(date.as_str()),
            _ => None,
        })
        .max()
}

/// Everything needed to render tiles, shared across requests.
pub struct RenderContext {
    pub index: CellIndex,
    pub dictionary: Dictionary,
    pub cell_cache: CellCache,
    /// Finer (positive) or coarser charts than usual at each zoom.
    pub detail: i32,
}

/// Render a single tile to uncompressed MVT bytes, or `None` if no chart draws
/// anything on it.
pub fn render_tile_pbf(ctx: &RenderContext, z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    let coordinate = TileCoordinate { z, x, y };
    let bands = ctx
        .index
        .candidate_bands(&tile_bounds(&coordinate), z, ctx.detail);
    let bands = bands.iter().map(|cells| {
        cells
            .iter()
            .map(|cell| ctx.cell_cache.get_or_load(cell, &ctx.dictionary))
            .collect()
    });
    encode_chart_tile(coordinate, bands).map(|tile| tile.to_bytes())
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
        let [a, b, c] = ["a.A", "b.A", "c.A"].map(|path| CellEntry {
            editions: vec![path.into()],
            band: 'A',
        });
        let first_a = cache.get_or_load(&a, &dict);
        cache.get_or_load(&b, &dict);
        cache.get_or_load(&c, &dict); // evicts a, keeps b
        let inner = cache.inner.lock().unwrap();
        assert!(!inner.map.contains_key(&a.editions[0]));
        assert!(inner.map.contains_key(&b.editions[0]) && inner.map.contains_key(&c.editions[0]));
        assert_eq!(inner.order.len(), 2);
        drop(inner);
        assert!(!Arc::ptr_eq(&first_a, &cache.get_or_load(&a, &dict)));
    }

    #[test]
    fn edition_date_is_the_latest_full_date() {
        let feature = |key: &str, value: &str| NormalizedFeature {
            attributes: vec![Attribute {
                key: key.to_string(),
                value: AttributeValue::String(value.to_string()),
            }],
            ..NormalizedFeature::default()
        };
        let cell = [
            feature("NMDATE", "20140602"),
            feature("RECDAT", "20141006"),
            feature("RECDAT", "2015"),
            feature("OBJNAM", "99999999"),
        ];
        assert_eq!(edition_date(&cell), Some("20141006"));
        assert_eq!(edition_date(&[]), None);
    }
}
