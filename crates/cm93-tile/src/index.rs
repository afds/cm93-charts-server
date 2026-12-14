//! Tile coordinate math.
//!
//! Port of `src/cm93/tile_index.cpp` plus the `TileCoordinate`/`GeoBounds`/
//! `TileRange` types from `tiler.h`/`tile_index.h`. Standard XYZ Web Mercator
//! tiling: longitude normalized to [-180, 180), latitude clamped to the
//! Mercator limit.

/// A z/x/y tile in the Web Mercator grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileCoordinate {
    pub z: u32,
    pub x: u32,
    pub y: u32,
}

/// Axis-aligned geographic bounds in WGS84 degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoBounds {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

/// Inclusive componentwise range of tiles at one zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRange {
    pub min: TileCoordinate,
    pub max: TileCoordinate,
}

const PI: f64 = std::f64::consts::PI;
const HALF_TURN_DEGREES: f64 = 180.0;
const FULL_TURN_DEGREES: f64 = 360.0;
const DEGREES_TO_RADIANS: f64 = PI / 180.0;
const RADIANS_TO_DEGREES: f64 = 180.0 / PI;
const MERCATOR_LATITUDE_LIMIT: f64 = 85.05112877980659;

fn normalize_longitude(lon_deg: f64) -> f64 {
    if !lon_deg.is_finite() {
        return 0.0;
    }
    let mut normalized = (lon_deg + HALF_TURN_DEGREES) % FULL_TURN_DEGREES;
    if normalized < 0.0 {
        normalized += FULL_TURN_DEGREES;
    }
    normalized - HALF_TURN_DEGREES
}

fn clamp_latitude(lat_deg: f64) -> f64 {
    if !lat_deg.is_finite() {
        return 0.0;
    }
    lat_deg.clamp(-MERCATOR_LATITUDE_LIMIT, MERCATOR_LATITUDE_LIMIT)
}

fn clamp_index(value: f64, n: f64) -> f64 {
    let max_tile = (n - 1.0).max(0.0);
    let upper = max_tile.min(u32::MAX as f64);
    value.clamp(0.0, upper)
}

fn mercator_to_latitude(y_index: f64, n: f64) -> f64 {
    let mercator = 1.0 - (2.0 * y_index) / n;
    let lat_rad = (PI * mercator).sinh().atan();
    lat_rad * RADIANS_TO_DEGREES
}

/// Convert a lon/lat (degrees) to the XYZ tile containing it at `zoom`.
pub fn lonlat_to_tile(lon_deg: f64, lat_deg: f64, zoom: u32) -> TileCoordinate {
    let lon = normalize_longitude(lon_deg);
    let lat = clamp_latitude(lat_deg);
    let lat_rad = lat * DEGREES_TO_RADIANS;
    let n = (zoom as f64).exp2();

    let x = (lon + HALF_TURN_DEGREES) / FULL_TURN_DEGREES * n;
    let tan_lat = lat_rad.tan();
    let sec_lat = 1.0 / lat_rad.cos();
    let y = (1.0 - (tan_lat + sec_lat).ln() / PI) * 0.5 * n;

    TileCoordinate {
        z: zoom,
        x: clamp_index(x, n) as u32,
        y: clamp_index(y, n) as u32,
    }
}

/// Geographic bounds covered by a tile.
pub fn tile_bounds(tile: &TileCoordinate) -> GeoBounds {
    let n = (tile.z as f64).exp2();
    let x = tile.x as f64;
    let y = tile.y as f64;

    GeoBounds {
        west: x / n * FULL_TURN_DEGREES - HALF_TURN_DEGREES,
        east: (x + 1.0) / n * FULL_TURN_DEGREES - HALF_TURN_DEGREES,
        north: mercator_to_latitude(y, n),
        south: mercator_to_latitude(y + 1.0, n),
    }
}

/// Inclusive tile range covering `bounds` at `zoom`. East/south are treated as
/// exclusive by nudging them just inside, matching the C++ `TileRangeForBounds`.
pub fn tile_range_for_bounds(bounds: &GeoBounds, zoom: u32) -> TileRange {
    let exclusive_east = {
        let east_limit = HALF_TURN_DEGREES.next_down();
        if !bounds.east.is_finite() {
            east_limit
        } else {
            let clamped = bounds.east.clamp(-HALF_TURN_DEGREES, HALF_TURN_DEGREES);
            if clamped >= HALF_TURN_DEGREES {
                east_limit
            } else {
                clamped.next_down()
            }
        }
    };

    let exclusive_south = {
        let south_limit = -MERCATOR_LATITUDE_LIMIT;
        let north_limit = MERCATOR_LATITUDE_LIMIT;
        if !bounds.south.is_finite() {
            south_limit.next_up()
        } else {
            let clamped = bounds.south.clamp(south_limit, north_limit);
            if clamped >= north_limit {
                north_limit
            } else {
                clamped.next_up()
            }
        }
    };

    let northwest = lonlat_to_tile(bounds.west, bounds.north, zoom);
    let southeast = lonlat_to_tile(exclusive_east, exclusive_south, zoom);

    TileRange {
        min: TileCoordinate {
            z: zoom,
            x: northwest.x.min(southeast.x),
            y: northwest.y.min(southeast.y),
        },
        max: TileCoordinate {
            z: zoom,
            x: northwest.x.max(southeast.x),
            y: northwest.y.max(southeast.y),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_maps_to_tile_zero_at_z0() {
        // At zoom 0 the whole world is one tile.
        let t = lonlat_to_tile(0.0, 0.0, 0);
        assert_eq!(t, TileCoordinate { z: 0, x: 0, y: 0 });
    }

    #[test]
    fn z1_quadrants() {
        // NW quadrant: negative lon, positive lat → (0,0). SE: positive lon,
        // negative lat → (1,1).
        assert_eq!(
            lonlat_to_tile(-90.0, 45.0, 1),
            TileCoordinate { z: 1, x: 0, y: 0 }
        );
        assert_eq!(
            lonlat_to_tile(90.0, -45.0, 1),
            TileCoordinate { z: 1, x: 1, y: 1 }
        );
    }

    #[test]
    fn tile_bounds_round_trip_contains_center() {
        let tile = TileCoordinate { z: 5, x: 10, y: 12 };
        let b = tile_bounds(&tile);
        let clon = (b.west + b.east) / 2.0;
        let clat = (b.north + b.south) / 2.0;
        assert_eq!(lonlat_to_tile(clon, clat, 5), tile);
    }
}
