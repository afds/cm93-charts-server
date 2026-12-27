//! MVT geometry command encoding.
//!
//! Port of `src/cm93/geometry_encoder.cpp`. Turns quantized geometry into the
//! packed `MoveTo`/`LineTo`/`ClosePath` command+parameter integer stream the
//! vector-tile spec defines (command integer = `(count << 3) | id`, parameters
//! are zigzag-encoded deltas). Exterior rings are emitted clockwise, holes
//! counter-clockwise.

use cm93_normalize::{LineString, LonLat, Polygon};

use crate::index::TileCoordinate;
use crate::quantize::{
    QuantizationOptions, QuantizedPoint, quantize_line_string, quantize_lonlat, quantize_polygon,
};

const MOVE_TO_ID: u32 = 1;
pub(crate) const LINE_TO_ID: u32 = 2;
const CLOSE_PATH_ID: u32 = 7;
const COMMAND_ID_MASK: u32 = 0x7;
const MAX_COMMAND_COUNT: u32 = u32::MAX >> 3;

/// Geometry encoding options: quantization plus (currently unused) epsilons
/// kept for parity with the C++ struct.
#[derive(Debug, Clone, Copy)]
pub struct GeometryEncodingOptions {
    pub quantization: QuantizationOptions,
    pub line_epsilon: f64,
    pub polygon_epsilon: f64,
}

impl Default for GeometryEncodingOptions {
    fn default() -> Self {
        GeometryEncodingOptions {
            quantization: QuantizationOptions::default(),
            line_epsilon: 1.0,
            polygon_epsilon: 1.0,
        }
    }
}

/// The encoded command stream plus emptiness/degeneracy flags.
#[derive(Debug, Clone, Default)]
pub struct EncodedGeometry {
    pub commands: Vec<u32>,
    pub is_empty: bool,
    pub is_degenerate: bool,
}

impl EncodedGeometry {
    fn empty() -> Self {
        EncodedGeometry {
            commands: Vec::new(),
            is_empty: true,
            is_degenerate: false,
        }
    }
}

/// Result of encoding: the geometry plus any warnings raised during quantization.
#[derive(Debug, Clone, Default)]
pub struct GeometryEncodingResult {
    pub geometry: EncodedGeometry,
    pub warnings: Vec<String>,
}

pub(crate) fn encode_command(id: u32, count: u32) -> u32 {
    let clamped = count.min(MAX_COMMAND_COUNT);
    (clamped << 3) | (id & COMMAND_ID_MASK)
}

pub(crate) fn to_command_count(count: usize) -> u32 {
    if count > MAX_COMMAND_COUNT as usize {
        MAX_COMMAND_COUNT
    } else {
        count as u32
    }
}

pub(crate) fn zigzag_encode(value: i32) -> u32 {
    ((value << 1) ^ (value >> 31)) as u32
}

fn clamp_to_i32(value: i64) -> i32 {
    value.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn compute_delta(current: i32, previous: i32) -> i32 {
    clamp_to_i32(current as i64 - previous as i64)
}

/// Signed area of a ring (shoelace), skipping the duplicate closing point.
fn compute_signed_area(ring: &[QuantizedPoint]) -> f64 {
    if ring.len() < 2 {
        return 0.0;
    }
    let is_closed = ring.first() == ring.last();
    let limit = if is_closed && ring.len() > 1 {
        ring.len() - 1
    } else {
        ring.len()
    };
    if limit < 2 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..limit {
        let current = ring[i];
        let next = ring[(i + 1) % limit];
        area += current.x as f64 * next.y as f64 - next.x as f64 * current.y as f64;
    }
    area * 0.5
}

/// Reverse a ring's winding while keeping its closing point in place.
fn reverse_ring_preserve_closure(ring: &mut Vec<QuantizedPoint>) {
    if ring.len() < 2 {
        return;
    }
    let is_closed = ring.first() == ring.last();
    if is_closed {
        ring.pop();
        ring.reverse();
        let closing = ring[0];
        ring.push(closing);
    } else {
        ring.reverse();
    }
}

/// Flip a ring's winding if it doesn't match the desired orientation
/// (exterior wants clockwise, i.e. positive area in this coordinate system).
fn ensure_ring_orientation(ring: &mut Vec<QuantizedPoint>, want_clockwise: bool) {
    if ring.len() < 3 {
        return;
    }
    let area = compute_signed_area(ring);
    if !area.is_finite() || area == 0.0 {
        return;
    }
    let is_clockwise = area > 0.0;
    if is_clockwise != want_clockwise {
        reverse_ring_preserve_closure(ring);
    }
}

pub(crate) fn encode_move_to(commands: &mut Vec<u32>, dx: i32, dy: i32) {
    commands.push(encode_command(MOVE_TO_ID, to_command_count(1)));
    commands.push(zigzag_encode(dx));
    commands.push(zigzag_encode(dy));
}

pub(crate) fn emit_close_path(commands: &mut Vec<u32>) {
    commands.push(encode_command(CLOSE_PATH_ID, to_command_count(1)));
}

/// Encode a point as a single MoveTo from the tile origin.
pub fn encode_point_geometry(
    tile: &TileCoordinate,
    point: &LonLat,
    options: &GeometryEncodingOptions,
) -> GeometryEncodingResult {
    let quantized = quantize_lonlat(tile, point.lon, point.lat, &options.quantization);
    let mut commands = Vec::with_capacity(3);
    let dx = compute_delta(quantized.x, 0);
    let dy = compute_delta(quantized.y, 0);
    encode_move_to(&mut commands, dx, dy);
    GeometryEncodingResult {
        geometry: EncodedGeometry {
            commands,
            is_empty: false,
            is_degenerate: false,
        },
        warnings: Vec::new(),
    }
}

/// Encode a polyline as MoveTo(first) + LineTo(rest).
pub fn encode_line_string_geometry(
    tile: &TileCoordinate,
    line: &LineString,
    options: &GeometryEncodingOptions,
) -> GeometryEncodingResult {
    let mut warnings = Vec::new();
    let quantized = quantize_line_string(tile, line, &options.quantization, &mut warnings);

    if quantized.is_degenerate || quantized.points.len() < 2 {
        return GeometryEncodingResult {
            geometry: EncodedGeometry {
                is_degenerate: true,
                ..EncodedGeometry::empty()
            },
            warnings,
        };
    }

    let mut commands = Vec::with_capacity(4 + (quantized.points.len() - 1) * 2);
    let mut cursor_x = 0;
    let mut cursor_y = 0;

    let first = quantized.points[0];
    encode_move_to(
        &mut commands,
        compute_delta(first.x, cursor_x),
        compute_delta(first.y, cursor_y),
    );
    cursor_x = first.x;
    cursor_y = first.y;

    let segment_count = quantized.points.len() - 1;
    if segment_count > 0 {
        commands.push(encode_command(LINE_TO_ID, to_command_count(segment_count)));
        for &point in &quantized.points[1..] {
            commands.push(zigzag_encode(compute_delta(point.x, cursor_x)));
            commands.push(zigzag_encode(compute_delta(point.y, cursor_y)));
            cursor_x = point.x;
            cursor_y = point.y;
        }
    }

    GeometryEncodingResult {
        geometry: EncodedGeometry {
            commands,
            is_empty: false,
            is_degenerate: false,
        },
        warnings,
    }
}

/// Encode a polygon as a sequence of (MoveTo + LineTo + ClosePath) per ring,
/// with exterior clockwise and holes counter-clockwise.
pub fn encode_polygon_geometry(
    tile: &TileCoordinate,
    polygon: &Polygon,
    options: &GeometryEncodingOptions,
) -> GeometryEncodingResult {
    let mut warnings = Vec::new();
    let mut quantized = quantize_polygon(tile, polygon, &options.quantization, &mut warnings);

    if quantized.is_degenerate || quantized.rings.is_empty() {
        return GeometryEncodingResult {
            geometry: EncodedGeometry {
                is_degenerate: true,
                ..EncodedGeometry::empty()
            },
            warnings,
        };
    }

    for (ring_index, ring) in quantized.rings.iter_mut().enumerate() {
        ensure_ring_orientation(ring, ring_index == 0);
    }

    let mut commands = Vec::new();
    let mut cursor_x = 0;
    let mut cursor_y = 0;

    for ring in &quantized.rings {
        if ring.len() < 2 {
            continue;
        }
        let is_closed = ring.first() == ring.last();
        let vertex_count = if is_closed && ring.len() > 1 {
            ring.len() - 1
        } else {
            ring.len()
        };
        if vertex_count == 0 {
            continue;
        }

        let first = ring[0];
        encode_move_to(
            &mut commands,
            compute_delta(first.x, cursor_x),
            compute_delta(first.y, cursor_y),
        );
        cursor_x = first.x;
        cursor_y = first.y;

        let segment_count = vertex_count - 1;
        if segment_count > 0 {
            commands.push(encode_command(LINE_TO_ID, to_command_count(segment_count)));
            for &point in &ring[1..vertex_count] {
                commands.push(zigzag_encode(compute_delta(point.x, cursor_x)));
                commands.push(zigzag_encode(compute_delta(point.y, cursor_y)));
                cursor_x = point.x;
                cursor_y = point.y;
            }
        }

        emit_close_path(&mut commands);
        cursor_x = first.x;
        cursor_y = first.y;
    }

    let is_degenerate = commands.is_empty();
    GeometryEncodingResult {
        geometry: EncodedGeometry {
            commands,
            is_empty: false,
            is_degenerate,
        },
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_encodes_single_moveto() {
        let tile = TileCoordinate { z: 0, x: 0, y: 0 };
        let r = encode_point_geometry(
            &tile,
            &LonLat { lon: 0.0, lat: 0.0 },
            &GeometryEncodingOptions::default(),
        );
        // MoveTo command + 2 params.
        assert_eq!(r.geometry.commands.len(), 3);
        assert_eq!(r.geometry.commands[0], encode_command(MOVE_TO_ID, 1));
        assert!(!r.geometry.is_empty);
    }

    #[test]
    fn zigzag_matches_spec() {
        assert_eq!(zigzag_encode(0), 0);
        assert_eq!(zigzag_encode(-1), 1);
        assert_eq!(zigzag_encode(1), 2);
        assert_eq!(zigzag_encode(-2), 3);
    }
}
