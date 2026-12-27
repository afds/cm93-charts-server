//! Tests for the server's chart tiles, on synthetic features. All use tile
//! 2/2/1 (longitudes 0..90, northern hemisphere); `at` places a point by its
//! position in that tile, where 0..1 spans the tile.

use std::cell::Cell;
use std::sync::Arc;

use cm93_normalize::{Geometry, LineString, LonLat, NormalizedFeature, Polygon};
use cm93_tile::vector_tile::tile::Feature;
use cm93_tile::{ChartFeature, Tile, TileCoordinate, encode_chart_tile};

const TILE: TileCoordinate = TileCoordinate { z: 2, x: 2, y: 1 };

type Ring = Vec<(i32, i32)>;

fn at(x: f64, y: f64) -> LonLat {
    let mercator = std::f64::consts::PI * (1.0 - y) / 2.0;
    LonLat {
        lon: x * 90.0,
        lat: mercator.sinh().atan().to_degrees(),
    }
}

fn line(points: &[(f64, f64)]) -> LineString {
    LineString {
        points: points.iter().map(|&(x, y)| at(x, y)).collect(),
    }
}

fn feature(class: &str, geometry: Geometry) -> ChartFeature {
    ChartFeature::new(NormalizedFeature {
        class_name: class.to_string(),
        geometry,
        ..NormalizedFeature::default()
    })
    .unwrap()
}

fn square(class: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> ChartFeature {
    let ring = line(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]);
    feature(class, Geometry::Polygon(Polygon { rings: vec![ring] }))
}

fn band(features: Vec<ChartFeature>) -> Vec<Arc<Vec<ChartFeature>>> {
    vec![Arc::new(features)]
}

fn layer<'a>(tile: &'a Tile, name: &str) -> &'a [Feature] {
    tile.layers
        .iter()
        .find(|l| l.name == name)
        .map_or(&[], |l| &l.features)
}

/// Decode a feature's paths by the MVT spec: ClosePath keeps the cursor.
fn paths(feature: &Feature) -> Vec<Ring> {
    let unzigzag = |v: u32| (v >> 1) as i32 ^ -((v & 1) as i32);
    let (mut out, mut x, mut y, mut i) = (Vec::new(), 0, 0, 0);
    let g = &feature.geometry;
    while i < g.len() {
        let (command, count) = (g[i] & 7, g[i] >> 3);
        i += 1;
        if command == 7 {
            continue;
        }
        for _ in 0..count {
            x += unzigzag(g[i]);
            y += unzigzag(g[i + 1]);
            i += 2;
            if command == 1 {
                out.push(Vec::new());
            }
            out.last_mut().unwrap().push((x, y));
        }
    }
    out
}

fn area(ring: &Ring) -> f64 {
    let next = ring.iter().cycle().skip(1);
    let doubled: i64 = ring
        .iter()
        .zip(next)
        .map(|(a, b)| a.0 as i64 * b.1 as i64 - b.0 as i64 * a.1 as i64)
        .sum();
    doubled as f64 / 2.0
}

/// Total area drawn in `name`, as a fraction of the tile (margin included).
fn drawn_area(tile: &Tile, name: &str) -> f64 {
    let rings = layer(tile, name).iter().flat_map(paths);
    rings.map(|r| area(&r)).sum::<f64>() / (4096.0 * 4096.0)
}

#[test]
fn line_is_cut_at_the_edge_not_bent() {
    // Climbs from (-0.5, 0) to (0.5, 1): crosses the left edge at y = 0.5.
    let coast = feature("COALNE", Geometry::Line(line(&[(-0.5, 0.0), (0.5, 1.0)])));
    let tile = encode_chart_tile(TILE, [band(vec![coast])]).unwrap();
    let paths = paths(&layer(&tile, "coastlines")[0]);
    let (x, y) = paths[0][0];
    assert!((-64..=0).contains(&x), "starts in the margin, got {x}");
    assert!((y - x - 2048).abs() <= 1, "still on the line: ({x}, {y})");
}

#[test]
fn line_leaving_and_returning_becomes_two() {
    let coast = line(&[(0.5, 0.2), (1.5, 0.2), (1.5, 0.8), (0.5, 0.8)]);
    let coast = feature("COALNE", Geometry::Line(coast));
    let tile = encode_chart_tile(TILE, [band(vec![coast])]).unwrap();
    assert_eq!(paths(&layer(&tile, "coastlines")[0]).len(), 2);
}

#[test]
fn passing_outside_draws_nothing() {
    // The bounding box covers the corner of the tile; the line does not.
    let coast = feature("COALNE", Geometry::Line(line(&[(-0.5, 0.2), (0.2, -0.5)])));
    assert!(encode_chart_tile(TILE, [band(vec![coast])]).is_none());
}

#[test]
fn hole_lands_where_it_was_charted() {
    let rings = vec![
        line(&[(0.1, 0.1), (0.9, 0.1), (0.9, 0.9), (0.1, 0.9), (0.1, 0.1)]),
        line(&[(0.4, 0.4), (0.6, 0.4), (0.6, 0.6), (0.4, 0.6), (0.4, 0.4)]),
    ];
    let depth = feature("DEPARE", Geometry::Polygon(Polygon { rings }));
    let tile = encode_chart_tile(TILE, [band(vec![depth])]).unwrap();
    let rings = paths(&layer(&tile, "depth_areas")[0]);
    assert_eq!(rings.len(), 2);
    assert!(area(&rings[0]) > 0.0, "exterior first, positive area");
    assert!(area(&rings[1]) < 0.0, "hole has negative area");
    let xs: Vec<i32> = rings[1].iter().map(|p| p.0).collect();
    assert_eq!(
        (xs.iter().min(), xs.iter().max()),
        (Some(&1638), Some(&2458))
    );
}

#[test]
fn coarser_band_fills_only_what_the_finer_one_leaves() {
    let fine = band(vec![square("DEPARE", -0.5, -0.5, 0.5, 1.5)]);
    let coarse = band(vec![square("LNDARE", -0.5, -0.5, 1.5, 1.5)]);
    let tile = encode_chart_tile(TILE, [fine, coarse]).unwrap();

    let lefts = layer(&tile, "land_areas").iter().flat_map(paths).flatten();
    assert_eq!(lefts.map(|p| p.0).min(), Some(2048), "land over fine water");
    // Together they cover the tile and its margin exactly once.
    let total = drawn_area(&tile, "depth_areas") + drawn_area(&tile, "land_areas");
    assert!(
        (total - (4224.0f64 / 4096.0).powi(2)).abs() < 1e-9,
        "{total}"
    );
}

#[test]
fn coarser_points_and_lines_stay_out_of_the_finer_area() {
    let fine = band(vec![square("DEPARE", -0.5, -0.5, 0.5, 1.5)]);
    let coarse = band(vec![
        feature("SOUNDG", Geometry::Point(at(0.25, 0.5))),
        feature("SOUNDG", Geometry::Point(at(0.75, 0.5))),
        feature("DEPCNT", Geometry::Line(line(&[(0.1, 0.5), (0.9, 0.5)]))),
    ]);
    let tile = encode_chart_tile(TILE, [fine, coarse]).unwrap();

    let soundings: Vec<_> = layer(&tile, "soundings").iter().map(paths).collect();
    assert_eq!(soundings, [vec![vec![(3072, 2048)]]]);
    let mut contour = paths(&layer(&tile, "depth_contours")[0]).remove(0);
    contour.sort();
    assert_eq!((contour[0].0, contour.last().unwrap().0), (2048, 3686));
}

#[test]
fn a_band_without_fills_still_draws_over_the_coarser_one() {
    let fine = band(vec![feature("BOYLAT", Geometry::Point(at(0.5, 0.5)))]);
    let coarse = band(vec![square("DEPARE", -0.5, -0.5, 1.5, 1.5)]);
    let tile = encode_chart_tile(TILE, [fine, coarse]).unwrap();
    assert_eq!(layer(&tile, "lateral_buoys").len(), 1);
    assert_eq!(layer(&tile, "depth_areas").len(), 1);
}

#[test]
fn coarser_bands_are_not_loaded_once_the_tile_is_covered() {
    // Two neighbouring areas in opposite winding order, meeting mid-tile.
    let left = square("DEPARE", -0.5, -0.5, 0.5, 1.5);
    let right = line(&[
        (0.5, -0.5),
        (0.5, 1.5),
        (1.5, 1.5),
        (1.5, -0.5),
        (0.5, -0.5),
    ]);
    let right = feature("LNDARE", Geometry::Polygon(Polygon { rings: vec![right] }));
    let mut fine = Some(band(vec![left, right]));
    let loads = Cell::new(0);
    let bands = (0..3).map(|_| {
        loads.set(loads.get() + 1);
        fine.take().unwrap_or_default()
    });
    encode_chart_tile(TILE, bands).unwrap();
    assert_eq!(loads.get(), 1);
}

#[test]
fn feature_across_the_antimeridian_reaches_both_sides() {
    // Longitudes 170..190, as the normalizer leaves a cell crossing 180°.
    let area = || band(vec![square("DEPARE", 170.0 / 90.0, 0.2, 190.0 / 90.0, 0.4)]);
    let east = TileCoordinate { z: 2, x: 3, y: 1 };
    assert!(encode_chart_tile(east, [area()]).is_some());
    let west = TileCoordinate { z: 2, x: 0, y: 1 };
    let tile = encode_chart_tile(west, [area()]).unwrap();
    let ring = &paths(&layer(&tile, "depth_areas")[0])[0];
    assert_eq!(ring.iter().map(|p| p.0).max(), Some(455), "10° of 90°");
}

#[test]
fn bookkeeping_objects_alone_do_not_make_a_tile() {
    let meta = band(vec![square("_m_sor", -0.5, -0.5, 1.5, 1.5)]);
    assert!(encode_chart_tile(TILE, [meta]).is_none());
}

#[test]
fn a_huge_area_still_covers_a_high_zoom_tile() {
    // The batch binner skips features spanning this many tiles.
    let tile = TileCoordinate {
        z: 16,
        x: 40_000,
        y: 20_000,
    };
    let area = band(vec![square("LNDARE", 0.0, 0.0, 1.0, 1.0)]);
    let tile = encode_chart_tile(tile, [area]).unwrap();
    assert!((drawn_area(&tile, "land_areas") - (4224.0f64 / 4096.0).powi(2)).abs() < 1e-9);
}
