//! Coordinate quantization to tile-local integer grid.
//!
//! Port of `src/cm93/quantization.cpp`. Projects lon/lat into a tile's local
//! `[0, extent]` integer grid, deduplicates consecutive points, closes polygon
//! rings, and flags degenerate (collapsed) geometry.

use cm93_normalize::{LineString, Polygon};

use crate::index::TileCoordinate;

const MIN_MERCATOR_LAT: f64 = -85.05112877980659;
const MAX_MERCATOR_LAT: f64 = 85.05112877980659;
const PI: f64 = std::f64::consts::PI;

/// Options controlling quantization. `extent` is the tile grid size (MVT
/// default 4096); `epsilon` is the degeneracy tolerance.
#[derive(Debug, Clone, Copy)]
pub struct QuantizationOptions {
    pub extent: u32,
    pub epsilon: f64,
}

impl Default for QuantizationOptions {
    fn default() -> Self {
        QuantizationOptions {
            extent: 4096,
            epsilon: 1e-6,
        }
    }
}

/// A tile-local integer point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuantizedPoint {
    pub x: i32,
    pub y: i32,
}

/// A quantized polyline plus a degeneracy flag.
#[derive(Debug, Clone, Default)]
pub struct QuantizedLineString {
    pub points: Vec<QuantizedPoint>,
    pub is_degenerate: bool,
}

/// A quantized polygon (closed rings) plus a degeneracy flag.
#[derive(Debug, Clone, Default)]
pub struct QuantizedPolygon {
    pub rings: Vec<Vec<QuantizedPoint>>,
    pub is_degenerate: bool,
}

fn clamp_latitude(lat_deg: f64) -> f64 {
    lat_deg.clamp(MIN_MERCATOR_LAT, MAX_MERCATOR_LAT)
}

fn wrap_unit_interval(value: f64) -> f64 {
    if value.is_nan() || value.is_infinite() {
        return 0.0;
    }
    let mut v = value - value.floor();
    if v < 0.0 {
        v += 1.0;
    }
    if v >= 1.0 {
        v = 0.0;
    }
    v
}

fn project_to_tile(lon: f64, lat: f64, tile: &TileCoordinate) -> (f64, f64) {
    let tiles_per_axis = (tile.z as f64).exp2();

    let normalized_lon = wrap_unit_interval((lon + 180.0) / 360.0);
    let x_tile = normalized_lon * tiles_per_axis;

    let clamped_lat = clamp_latitude(lat);
    let lat_rad = clamped_lat * (PI / 180.0);
    let mercator = ((PI * 0.25) + (lat_rad * 0.5)).tan().ln();
    let y_tile = (1.0 - mercator / PI) * 0.5 * tiles_per_axis;

    (x_tile, y_tile)
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

fn resolve_extent(options: &QuantizationOptions) -> u32 {
    if options.extent == 0 {
        4096
    } else {
        options.extent
    }
}

fn make_quantized_point(offset_x: f64, offset_y: f64, extent: u32) -> QuantizedPoint {
    let extent_d = extent as f64;
    // C++ uses std::lround (round half away from zero).
    let rounded_x = (offset_x * extent_d).round() as i64;
    let rounded_y = (offset_y * extent_d).round() as i64;
    QuantizedPoint {
        x: rounded_x.clamp(0, extent as i64) as i32,
        y: rounded_y.clamp(0, extent as i64) as i32,
    }
}

fn deduplicate_consecutive(points: &[QuantizedPoint]) -> Vec<QuantizedPoint> {
    let mut out = Vec::with_capacity(points.len());
    let mut last: Option<QuantizedPoint> = None;
    for &p in points {
        if last == Some(p) {
            continue;
        }
        out.push(p);
        last = Some(p);
    }
    out
}

fn ring_signed_area(ring: &[QuantizedPoint]) -> f64 {
    if ring.len() < 2 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..ring.len() - 1 {
        let current = ring[i];
        let next = ring[i + 1];
        area += current.x as f64 * next.y as f64 - next.x as f64 * current.y as f64;
    }
    area * 0.5
}

/// Quantize a single lon/lat into the tile-local grid.
pub fn quantize_lonlat(
    tile: &TileCoordinate,
    lon: f64,
    lat: f64,
    options: &QuantizationOptions,
) -> QuantizedPoint {
    let (x_tile, y_tile) = project_to_tile(lon, lat, tile);
    let offset_x = clamp01(x_tile - tile.x as f64);
    let offset_y = clamp01(y_tile - tile.y as f64);
    make_quantized_point(offset_x, offset_y, resolve_extent(options))
}

/// Quantize a polyline, deduplicating and flagging degeneracy.
pub fn quantize_line_string(
    tile: &TileCoordinate,
    line: &LineString,
    options: &QuantizationOptions,
    warnings: &mut Vec<String>,
) -> QuantizedLineString {
    let quantized: Vec<QuantizedPoint> = line
        .points
        .iter()
        .map(|p| quantize_lonlat(tile, p.lon, p.lat, options))
        .collect();

    let mut result = QuantizedLineString {
        points: deduplicate_consecutive(&quantized),
        is_degenerate: false,
    };

    if result.points.len() < 2 {
        result.is_degenerate = true;
        warnings.push("Line quantized to degenerate geometry".to_string());
        return result;
    }

    if is_degenerate_line_string(&result.points, options.epsilon) {
        result.is_degenerate = true;
        warnings.push("Line quantized to degenerate geometry".to_string());
    }

    result
}

/// Quantize a polygon: quantize each ring, close it, drop collapsed rings, and
/// flag degeneracy. If the exterior ring (index 0) collapses, the whole polygon
/// is dropped.
pub fn quantize_polygon(
    tile: &TileCoordinate,
    polygon: &Polygon,
    options: &QuantizationOptions,
    warnings: &mut Vec<String>,
) -> QuantizedPolygon {
    let mut result = QuantizedPolygon::default();
    let mut exterior_ring_survived = false;

    for (ring_index, ring) in polygon.rings.iter().enumerate() {
        if ring.points.is_empty() {
            warnings.push(format!(
                "Ring {ring_index} contains no points; dropping ring"
            ));
            continue;
        }

        let quantized: Vec<QuantizedPoint> = ring
            .points
            .iter()
            .map(|p| quantize_lonlat(tile, p.lon, p.lat, options))
            .collect();
        let mut quantized_ring = deduplicate_consecutive(&quantized);

        if quantized_ring.is_empty() {
            warnings.push(format!(
                "Ring {ring_index} collapsed during quantization; dropping ring"
            ));
            continue;
        }

        if quantized_ring.first() != quantized_ring.last() {
            quantized_ring.push(quantized_ring[0]);
        }

        if quantized_ring.len() < 4 {
            warnings.push(format!(
                "Ring {ring_index} collapsed to fewer than 4 points; dropping ring"
            ));
            continue;
        }

        result.rings.push(quantized_ring);
        if ring_index == 0 {
            exterior_ring_survived = true;
        }
    }

    if !exterior_ring_survived && !result.rings.is_empty() {
        result.rings.clear();
        result.is_degenerate = true;
        warnings.push("Polygon exterior ring collapsed during quantization".to_string());
        return result;
    }

    if result.rings.is_empty() {
        result.is_degenerate = true;
        warnings.push("Polygon quantized to degenerate geometry".to_string());
        return result;
    }

    if is_degenerate_polygon(&result.rings, options.epsilon) {
        result.is_degenerate = true;
        warnings.push("Polygon quantized to degenerate geometry".to_string());
    }

    result
}

/// True when every segment of `points` is shorter than `epsilon` (so the line
/// has effectively zero length).
pub fn is_degenerate_line_string(points: &[QuantizedPoint], epsilon: f64) -> bool {
    if points.len() < 2 {
        return true;
    }
    let epsilon_value = epsilon.max(0.0);
    let epsilon_squared = epsilon_value * epsilon_value;
    for i in 1..points.len() {
        let prev = points[i - 1];
        let cur = points[i];
        let dx = cur.x as f64 - prev.x as f64;
        let dy = cur.y as f64 - prev.y as f64;
        if dx * dx + dy * dy > epsilon_squared {
            return false;
        }
    }
    true
}

/// True when every ring has near-zero area (so the polygon is collapsed).
pub fn is_degenerate_polygon(rings: &[Vec<QuantizedPoint>], epsilon: f64) -> bool {
    if rings.is_empty() {
        return true;
    }
    let tolerance = epsilon.abs();
    for ring in rings {
        if ring.len() < 4 {
            continue;
        }
        if ring_signed_area(ring).abs() > tolerance {
            return false;
        }
    }
    true
}
