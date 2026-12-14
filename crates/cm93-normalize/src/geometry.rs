//! Geometry transform and assembly.
//!
//! Port of the geometry-building portion of `src/cm93/normalizer.cpp`:
//! the inverse-Mercator point transform, dateline-continuity longitude
//! adjustment, polyline assembly, and polygon ring assembly/validation.

use cm93_decode::{Cell, Feature, Point2D, Point3D};

use crate::types::{LineString, LonLat, Polygon, Position3D};

const SEMIMAJOR_AXIS_METERS: f64 = 6_378_388.0;
const RADIANS_TO_DEGREES: f64 = 180.0 / std::f64::consts::PI;
const LATITUDE_CLAMP_NORTH: f64 = 90.0;
const LATITUDE_CLAMP_SOUTH: f64 = -90.0;
const HEIGHT_SPECIAL_OFFSET: f64 = 12_000.0;
const HEIGHT_DIVISOR: f64 = 10.0;
const LON_WRAP: f64 = 360.0;
const DATELINE_THRESHOLD: f64 = 180.0;
pub(crate) const COORDINATE_EPSILON: f64 = 1e-9;

fn raw_points_equal(lhs: Point2D, rhs: Point2D) -> bool {
    lhs.x == rhs.x && lhs.y == rhs.y
}

pub(crate) fn lonlat_equal(lhs: LonLat, rhs: LonLat) -> bool {
    (lhs.lon - rhs.lon).abs() <= COORDINATE_EPSILON
        && (lhs.lat - rhs.lat).abs() <= COORDINATE_EPSILON
}

/// Format a per-feature warning, matching the C++ `add_warning` text.
pub(crate) fn warn(warnings: &mut Vec<String>, feature_index: usize, message: impl AsRef<str>) {
    warnings.push(format!("Feature {feature_index}: {}", message.as_ref()));
}

/// Inverse-Mercator transform of a raw cell point to lon/lat degrees.
/// Mirrors `transform_point`.
pub(crate) fn transform_point(cell: &Cell, point: Point2D) -> LonLat {
    let easting = cell.transform_x_origin + cell.transform_x_rate * point.x as f64;
    let northing = cell.transform_y_origin + cell.transform_y_rate * point.y as f64;

    let lon_rad = easting / SEMIMAJOR_AXIS_METERS;
    let mut lon_deg = lon_rad * RADIANS_TO_DEGREES;

    let exponent = (northing / SEMIMAJOR_AXIS_METERS).exp();
    let lat_rad = 2.0 * exponent.atan() - std::f64::consts::PI / 2.0;
    let mut lat_deg = lat_rad * RADIANS_TO_DEGREES;

    if !lat_deg.is_finite() {
        lat_deg = LATITUDE_CLAMP_NORTH.copysign(northing);
    } else {
        lat_deg = lat_deg.clamp(LATITUDE_CLAMP_SOUTH, LATITUDE_CLAMP_NORTH);
    }

    if !lon_deg.is_finite() {
        lon_deg = 0.0;
    }

    LonLat {
        lon: lon_deg,
        lat: lat_deg,
    }
}

/// Transform a 3D point, decoding the special height encoding (heights at or
/// above the 12000 offset are stored as meters+offset; below, as decimeters).
pub(crate) fn transform_point3d(cell: &Cell, point: Point3D) -> Position3D {
    let surface = transform_point(
        cell,
        Point2D {
            x: point.x,
            y: point.y,
        },
    );
    let mut height_m = point.z as f64;
    if height_m >= HEIGHT_SPECIAL_OFFSET {
        height_m -= HEIGHT_SPECIAL_OFFSET;
    } else {
        height_m /= HEIGHT_DIVISOR;
    }
    Position3D {
        lon: surface.lon,
        lat: surface.lat,
        height_m,
    }
}

/// Shift `lon` by whole turns so it stays within 180° of `previous`, keeping a
/// polyline continuous across the antimeridian. Mirrors `adjust_longitude`.
fn adjust_longitude(
    lon: f64,
    previous: Option<f64>,
    warned: &mut bool,
    warnings: &mut Vec<String>,
    feature_index: usize,
) -> f64 {
    let Some(prev) = previous else { return lon };
    if !lon.is_finite() {
        return lon;
    }

    let mut adjusted = lon;
    let mut delta = adjusted - prev;
    let mut crossed = false;

    while delta > DATELINE_THRESHOLD {
        adjusted -= LON_WRAP;
        delta = adjusted - prev;
        crossed = true;
    }
    while delta < -DATELINE_THRESHOLD {
        adjusted += LON_WRAP;
        delta = adjusted - prev;
        crossed = true;
    }

    if crossed && !*warned {
        warn(
            warnings,
            feature_index,
            "Dateline crossing detected; adjusted longitudes for continuity",
        );
        *warned = true;
    }

    adjusted
}

/// Assemble a polyline from a feature's geometry refs. Returns `None` when no
/// usable points were produced. Mirrors `build_line_string`.
pub(crate) fn build_line_string(
    cell: &Cell,
    feature: &Feature,
    feature_index: usize,
    warnings: &mut Vec<String>,
) -> Option<LineString> {
    let mut line = LineString::default();
    let mut last_raw_point: Option<Point2D> = None;
    let mut previous_lon: Option<f64> = None;
    let mut dateline_warned = false;

    for geometry_ref in &feature.geometry_refs {
        let Some(record) = cell.vector_records.get(geometry_ref.record_index as usize) else {
            warn(
                warnings,
                feature_index,
                format!(
                    "Vector record index {} out of range; skipping segment",
                    geometry_ref.record_index
                ),
            );
            continue;
        };
        if record.points.is_empty() {
            warn(
                warnings,
                feature_index,
                format!(
                    "Vector record {} is empty; skipping segment",
                    geometry_ref.record_index
                ),
            );
            continue;
        }

        let mut first_point_in_segment = true;
        let reverse = geometry_ref.segment_usage & 0x4 != 0;

        let mut process = |raw_point: Point2D,
                           line: &mut LineString,
                           last_raw_point: &mut Option<Point2D>,
                           previous_lon: &mut Option<f64>,
                           first_point_in_segment: &mut bool| {
            // Skip a segment's first point if it duplicates the prior segment's
            // last point (shared endpoint between chained vector records).
            if *first_point_in_segment
                && last_raw_point
                    .map(|lp| raw_points_equal(lp, raw_point))
                    .unwrap_or(false)
            {
                *first_point_in_segment = false;
                return;
            }

            let mut geo = transform_point(cell, raw_point);
            geo.lon = adjust_longitude(
                geo.lon,
                *previous_lon,
                &mut dateline_warned,
                warnings,
                feature_index,
            );

            line.points.push(geo);
            *last_raw_point = Some(raw_point);
            *previous_lon = Some(geo.lon);
            *first_point_in_segment = false;
        };

        if reverse {
            for raw_point in record.points.iter().rev() {
                process(
                    *raw_point,
                    &mut line,
                    &mut last_raw_point,
                    &mut previous_lon,
                    &mut first_point_in_segment,
                );
            }
        } else {
            for raw_point in &record.points {
                process(
                    *raw_point,
                    &mut line,
                    &mut last_raw_point,
                    &mut previous_lon,
                    &mut first_point_in_segment,
                );
            }
        }
    }

    if line.points.is_empty() {
        return None;
    }
    Some(line)
}

/// Assemble polygon rings from a feature's geometry refs. Segments are chained
/// until a ring returns to its starting raw point. Mirrors `build_polygon`.
pub(crate) fn build_polygon(
    cell: &Cell,
    feature: &Feature,
    feature_index: usize,
    warnings: &mut Vec<String>,
) -> Option<Polygon> {
    let mut polygon = Polygon::default();
    let mut ref_index = 0usize;
    let mut dateline_warned = false;

    while ref_index < feature.geometry_refs.len() {
        let mut ring = LineString::default();
        let mut ring_start_raw: Option<Point2D> = None;
        let mut last_raw_point: Option<Point2D> = None;
        let mut previous_lon: Option<f64> = None;
        let mut ring_closed = false;

        while ref_index < feature.geometry_refs.len() {
            let geometry_ref = feature.geometry_refs[ref_index];
            ref_index += 1;

            let Some(record) = cell.vector_records.get(geometry_ref.record_index as usize) else {
                warn(
                    warnings,
                    feature_index,
                    format!(
                        "Vector record index {} out of range; skipping segment",
                        geometry_ref.record_index
                    ),
                );
                continue;
            };
            if record.points.is_empty() {
                warn(
                    warnings,
                    feature_index,
                    format!(
                        "Vector record {} is empty; skipping segment",
                        geometry_ref.record_index
                    ),
                );
                continue;
            }

            let mut first_point_in_segment = true;
            let reverse = geometry_ref.segment_usage & 0x4 != 0;

            let mut process = |raw_point: Point2D,
                               ring: &mut LineString,
                               ring_start_raw: &mut Option<Point2D>,
                               last_raw_point: &mut Option<Point2D>,
                               previous_lon: &mut Option<f64>,
                               first_point_in_segment: &mut bool,
                               ring_closed: &mut bool| {
                if *first_point_in_segment
                    && last_raw_point
                        .map(|lp| raw_points_equal(lp, raw_point))
                        .unwrap_or(false)
                {
                    *first_point_in_segment = false;
                    return;
                }

                let mut geo = transform_point(cell, raw_point);
                geo.lon = adjust_longitude(
                    geo.lon,
                    *previous_lon,
                    &mut dateline_warned,
                    warnings,
                    feature_index,
                );

                ring.points.push(geo);

                if ring_start_raw.is_none() {
                    *ring_start_raw = Some(raw_point);
                }
                *last_raw_point = Some(raw_point);
                *previous_lon = Some(geo.lon);
                *first_point_in_segment = false;

                if ring_start_raw
                    .map(|s| raw_points_equal(s, raw_point))
                    .unwrap_or(false)
                    && ring.points.len() > 1
                {
                    *ring_closed = true;
                }
            };

            if reverse {
                for raw_point in record.points.iter().rev() {
                    process(
                        *raw_point,
                        &mut ring,
                        &mut ring_start_raw,
                        &mut last_raw_point,
                        &mut previous_lon,
                        &mut first_point_in_segment,
                        &mut ring_closed,
                    );
                    if ring_closed {
                        break;
                    }
                }
            } else {
                for raw_point in &record.points {
                    process(
                        *raw_point,
                        &mut ring,
                        &mut ring_start_raw,
                        &mut last_raw_point,
                        &mut previous_lon,
                        &mut first_point_in_segment,
                        &mut ring_closed,
                    );
                    if ring_closed {
                        break;
                    }
                }
            }

            if ring_closed {
                break;
            }
        }

        if ring.points.is_empty() {
            continue;
        }
        if !ring_closed {
            warn(
                warnings,
                feature_index,
                "Polygon ring did not close; dropping ring",
            );
            continue;
        }
        polygon.rings.push(ring);
    }

    if polygon.rings.is_empty() {
        return None;
    }
    Some(polygon)
}

/// True when a line has at least two points that differ. Mirrors
/// `has_distinct_points`.
pub(crate) fn has_distinct_points(line: &LineString) -> bool {
    if line.points.len() < 2 {
        return false;
    }
    line.points.windows(2).any(|w| !lonlat_equal(w[0], w[1]))
}

/// True when a ring's first and last points coincide (modulo longitude wrap).
/// Mirrors `ring_is_closed`.
pub(crate) fn ring_is_closed(ring: &LineString) -> bool {
    if ring.points.len() < 2 {
        return false;
    }
    let first = ring.points[0];
    let last = ring.points[ring.points.len() - 1];
    let lon_diff = remainder(first.lon - last.lon, LON_WRAP);
    lon_diff.abs() <= COORDINATE_EPSILON && (first.lat - last.lat).abs() <= COORDINATE_EPSILON
}

/// IEEE-754 `remainder` (round-to-nearest), matching C++ `std::remainder`.
/// Rust's `f64::rem_euclid`/`%` differ, so implement the round-half-to-even form.
fn remainder(x: f64, y: f64) -> f64 {
    let quotient = (x / y).round_ties_even();
    x - quotient * y
}
