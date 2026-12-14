//! Feature-to-tile binning.
//!
//! Port of `src/cm93/binning.cpp`. For each normalized feature and each zoom in
//! the configured range, computes which tiles the feature touches and records a
//! reference. Uses a minimal wrapped longitude interval so features near the
//! antimeridian bin to the smaller of the two possible spans.

use std::collections::BTreeMap;

use cm93_normalize::{Geometry, LonLat, NormalizedFeature};

use crate::index::{TileCoordinate, lonlat_to_tile};

const MIN_ALLOWED_ZOOM: u32 = 0;
const MAX_ALLOWED_ZOOM: u32 = 22;

/// A reference to a source feature by its index in the normalized feature list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeatureReference {
    pub feature_index: usize,
}

/// A tile and the features that touch it.
#[derive(Debug, Clone)]
pub struct TileWorkUnit {
    pub coordinate: TileCoordinate,
    pub features: Vec<FeatureReference>,
}

/// Binning configuration: zoom range and a per-feature tile guardrail.
#[derive(Debug, Clone, Copy)]
pub struct BinningOptions {
    pub min_zoom: u32,
    pub max_zoom: u32,
    pub max_tiles_per_feature: usize,
}

impl Default for BinningOptions {
    fn default() -> Self {
        BinningOptions {
            min_zoom: 6,
            max_zoom: 14,
            max_tiles_per_feature: 4096,
        }
    }
}

/// The binning output: tile work units plus warnings.
#[derive(Debug, Default, Clone)]
pub struct BinningResult {
    pub tiles: Vec<TileWorkUnit>,
    pub warnings: Vec<String>,
}

fn add_feature_warning(warnings: &mut Vec<String>, feature_index: usize, message: impl AsRef<str>) {
    warnings.push(format!("Feature {feature_index}: {}", message.as_ref()));
}

fn geometry_type_label(feature: &NormalizedFeature) -> &'static str {
    match feature.geometry {
        Geometry::Point(_) => "point",
        Geometry::Line(_) => "line string",
        Geometry::Polygon(_) => "polygon",
        Geometry::Point3D(_) => "point3d",
        Geometry::None => "none",
    }
}

/// Collect the representative lon/lat points used to bin a feature: all line
/// vertices, all polygon ring vertices, or the single (3D) point. Mirrors the
/// C++ `collect_points`.
fn collect_points(
    feature: &NormalizedFeature,
    feature_index: usize,
    warnings: &mut Vec<String>,
) -> Vec<LonLat> {
    let points: Vec<LonLat> = match &feature.geometry {
        Geometry::None => {
            add_feature_warning(
                warnings,
                feature_index,
                "geometry type is none; skipping feature",
            );
            return Vec::new();
        }
        Geometry::Point(p) => vec![*p],
        Geometry::Line(line) => {
            if line.points.is_empty() {
                add_feature_warning(
                    warnings,
                    feature_index,
                    "line string geometry has no points; skipping feature",
                );
                return Vec::new();
            }
            line.points.clone()
        }
        Geometry::Polygon(polygon) => {
            let total: usize = polygon.rings.iter().map(|r| r.points.len()).sum();
            if total == 0 {
                add_feature_warning(
                    warnings,
                    feature_index,
                    "polygon geometry has no points; skipping feature",
                );
                return Vec::new();
            }
            let mut pts = Vec::with_capacity(total);
            for ring in &polygon.rings {
                pts.extend_from_slice(&ring.points);
            }
            pts
        }
        Geometry::Point3D(p) => vec![LonLat {
            lon: p.lon,
            lat: p.lat,
        }],
    };

    if points.is_empty() {
        add_feature_warning(
            warnings,
            feature_index,
            format!(
                "{} geometry resolved to zero points; skipping feature",
                geometry_type_label(feature)
            ),
        );
        return Vec::new();
    }

    points
}

struct WrappedInterval {
    start: u32,
    span: u32,
}

/// Find the minimal wrapped interval of tile columns covering `xs` (sorted,
/// deduped) on a cyclic axis of `tiles_per_axis`. Mirrors the C++
/// `minimal_wrapped_interval`: the interval starts just after the largest gap.
fn minimal_wrapped_interval(xs: &[u32], tiles_per_axis: u32) -> WrappedInterval {
    if xs.is_empty() || tiles_per_axis == 0 {
        return WrappedInterval { start: 0, span: 0 };
    }
    if xs.len() == 1 {
        return WrappedInterval {
            start: xs[0],
            span: 1,
        };
    }

    let mut largest_gap = 0u32;
    let mut largest_gap_index = 0usize;
    for i in 0..xs.len() {
        let current = xs[i];
        let next = xs[(i + 1) % xs.len()];
        let gap = if next > current {
            next - current
        } else {
            next + tiles_per_axis - current
        };
        if gap > largest_gap {
            largest_gap = gap;
            largest_gap_index = i;
        }
    }

    let start = xs[(largest_gap_index + 1) % xs.len()];
    let end = xs[largest_gap_index];
    let span = if start <= end {
        end - start + 1
    } else {
        (tiles_per_axis - start) + (end + 1)
    };

    WrappedInterval { start, span }
}

/// Tile coverage of `points` at `zoom`: the minimal wrapped column interval
/// plus the inclusive row range. `points` must be non-empty.
fn tile_span(points: &[LonLat], zoom: u32) -> (WrappedInterval, u32, u32) {
    let mut xs: Vec<u32> = Vec::with_capacity(points.len());
    let mut min_y = u32::MAX;
    let mut max_y = 0u32;
    for point in points {
        let tile = lonlat_to_tile(point.lon, point.lat, zoom);
        xs.push(tile.x);
        min_y = min_y.min(tile.y);
        max_y = max_y.max(tile.y);
    }
    xs.sort_unstable();
    xs.dedup();
    (minimal_wrapped_interval(&xs, 1u32 << zoom), min_y, max_y)
}

/// True if `feature` bins to `tile` under the same coverage rule as
/// [`bin_normalized_features`], but for one tile and without the
/// `max_tiles_per_feature` guardrail — it never enumerates tiles, so a feature
/// spanning millions of tiles at high zoom is still found.
pub fn feature_touches_tile(feature: &NormalizedFeature, tile: &TileCoordinate) -> bool {
    let points = collect_points(feature, 0, &mut Vec::new());
    if points.is_empty() {
        return false;
    }
    if tile.z > MAX_ALLOWED_ZOOM {
        return false;
    }
    let (interval, min_y, max_y) = tile_span(&points, tile.z);
    let n = 1u64 << tile.z;
    let dx = (tile.x as u64 + n - interval.start as u64) % n;
    dx < interval.span as u64 && (min_y..=max_y).contains(&tile.y)
}

/// Bin normalized features into per-tile work units across the zoom range.
pub fn bin_normalized_features(
    features: &[NormalizedFeature],
    options: &BinningOptions,
) -> BinningResult {
    let mut result = BinningResult::default();
    let mut warnings = Vec::new();

    let mut min_zoom = options.min_zoom;
    let mut max_zoom = options.max_zoom;

    if min_zoom > max_zoom {
        std::mem::swap(&mut min_zoom, &mut max_zoom);
        warnings.push("Swapped min_zoom and max_zoom to maintain ascending order".to_string());
    }

    let mut clamp_zoom = |value: u32, label: &str| -> u32 {
        let original = value;
        let clamped = value.clamp(MIN_ALLOWED_ZOOM, MAX_ALLOWED_ZOOM);
        if clamped != original {
            warnings.push(format!("Clamped {label} from {original} to {clamped}"));
        }
        clamped
    };
    min_zoom = clamp_zoom(min_zoom, "min_zoom");
    max_zoom = clamp_zoom(max_zoom, "max_zoom");

    if min_zoom > max_zoom {
        std::mem::swap(&mut min_zoom, &mut max_zoom);
        warnings.push("Adjusted zoom range after clamping to maintain ascending order".to_string());
    }
    if max_zoom < min_zoom {
        result.warnings = warnings;
        return result;
    }

    // BTreeMap keyed by (z,x,y) gives the same deterministic ordering as the
    // C++ std::map with TileCoordinateLess.
    let mut tile_features: BTreeMap<TileCoordinate, Vec<FeatureReference>> = BTreeMap::new();

    for (feature_index, feature) in features.iter().enumerate() {
        let points = collect_points(feature, feature_index, &mut warnings);
        if points.is_empty() {
            continue;
        }

        for zoom in min_zoom..=max_zoom {
            let tiles_per_axis = 1u32 << zoom;
            let (interval, min_y, max_y) = tile_span(&points, zoom);
            if interval.span == 0 {
                add_feature_warning(
                    &mut warnings,
                    feature_index,
                    format!("failed to resolve horizontal tile coverage at zoom {zoom}"),
                );
                continue;
            }

            let span_y = max_y - min_y + 1;
            let tile_count = interval.span as usize * span_y as usize;
            if tile_count > options.max_tiles_per_feature {
                add_feature_warning(
                    &mut warnings,
                    feature_index,
                    format!(
                        "zoom {zoom} tile coverage ({tile_count}) exceeds max_tiles_per_feature ({}); skipping zoom",
                        options.max_tiles_per_feature
                    ),
                );
                continue;
            }

            for dx in 0..interval.span {
                let x = (interval.start + dx) % tiles_per_axis;
                for y in min_y..=max_y {
                    tile_features
                        .entry(TileCoordinate { z: zoom, x, y })
                        .or_default()
                        .push(FeatureReference { feature_index });
                }
            }
        }
    }

    result.tiles.reserve(tile_features.len());
    for (coordinate, mut feature_refs) in tile_features {
        feature_refs.sort_by_key(|r| r.feature_index);
        feature_refs.dedup_by_key(|r| r.feature_index);
        result.tiles.push(TileWorkUnit {
            coordinate,
            features: feature_refs,
        });
    }

    result.warnings = warnings;
    result
}
