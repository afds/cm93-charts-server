//! Integration tests for the tiling pipeline on synthetic features.

use cm93_normalize::{Geometry, LineString, LonLat, NormalizedFeature, Polygon};
use cm93_tile::{
    BinningOptions, TileCoordinate, TileOptions, bin_normalized_features, encode_tile,
    feature_touches_tile, lonlat_to_tile, tile_features,
};

fn point_feature(lon: f64, lat: f64, class_name: &str) -> NormalizedFeature {
    NormalizedFeature {
        object_type: 1,
        class_code: "1".to_string(),
        class_name: class_name.to_string(),
        geometry: Geometry::Point(LonLat { lon, lat }),
        ..NormalizedFeature::default()
    }
}

#[test]
fn point_bins_to_one_tile_per_zoom() {
    let features = vec![point_feature(0.0, 0.0, "BOYSPP")];
    let opts = BinningOptions {
        min_zoom: 0,
        max_zoom: 3,
        max_tiles_per_feature: 4096,
    };
    let result = bin_normalized_features(&features, &opts);
    // One tile at each of zooms 0,1,2,3.
    assert_eq!(result.tiles.len(), 4);
    for unit in &result.tiles {
        assert_eq!(unit.features.len(), 1);
    }
}

#[test]
fn tile_features_produces_named_layer() {
    let features = vec![point_feature(10.0, 50.0, "BOYSPP")];
    let opts = TileOptions {
        binning: BinningOptions {
            min_zoom: 5,
            max_zoom: 5,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };
    let (tiles, _warnings) = tile_features(&features, &opts);
    assert_eq!(tiles.len(), 1);
    let layers: Vec<&str> = tiles[0]
        .tile
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    // BOYSPP maps to special_buoys.
    assert_eq!(layers, vec!["special_buoys"]);
    assert_eq!(tiles[0].tile.layers[0].features.len(), 1);
}

#[test]
fn empty_tile_is_skipped_unless_requested() {
    // A feature whose geometry collapses contributes no layer.
    let features = vec![NormalizedFeature {
        object_type: 1,
        class_code: "1".to_string(),
        class_name: "COALNE".to_string(),
        // A degenerate line (single repeated point) → collapses on encode.
        geometry: Geometry::Line(LineString {
            points: vec![LonLat { lon: 0.0, lat: 0.0 }],
        }),
        ..NormalizedFeature::default()
    }];
    let coordinate = TileCoordinate { z: 5, x: 16, y: 10 };
    let out = encode_tile(coordinate, &[0], &features, &TileOptions::default(), |_| {});
    assert!(out.is_none(), "degenerate-only tile should be skipped");
}

#[test]
fn polygon_layer_emits_one_feature() {
    let square = Polygon {
        rings: vec![LineString {
            points: vec![
                LonLat { lon: 0.0, lat: 0.0 },
                LonLat { lon: 0.5, lat: 0.0 },
                LonLat { lon: 0.5, lat: 0.5 },
                LonLat { lon: 0.0, lat: 0.5 },
                LonLat { lon: 0.0, lat: 0.0 },
            ],
        }],
    };
    let features = vec![NormalizedFeature {
        object_type: 42,
        class_code: "42".to_string(),
        class_name: "DEPARE".to_string(),
        geometry: Geometry::Polygon(square),
        ..NormalizedFeature::default()
    }];
    let opts = TileOptions {
        binning: BinningOptions {
            min_zoom: 8,
            max_zoom: 8,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };
    let (tiles, _w) = tile_features(&features, &opts);
    assert!(!tiles.is_empty());
    // Every produced tile should carry the depth_areas layer.
    for t in &tiles {
        assert!(t.tile.layers.iter().any(|l| l.name == "depth_areas"));
    }
}

fn square_polygon(west: f64, south: f64, east: f64, north: f64) -> NormalizedFeature {
    let ring = [
        (west, south),
        (east, south),
        (east, north),
        (west, north),
        (west, south),
    ];
    NormalizedFeature {
        object_type: 3,
        class_code: "1".to_string(),
        class_name: "LNDARE".to_string(),
        geometry: Geometry::Polygon(Polygon {
            rings: vec![LineString {
                points: ring.iter().map(|&(lon, lat)| LonLat { lon, lat }).collect(),
            }],
        }),
        ..NormalizedFeature::default()
    }
}

#[test]
fn touches_tile_finds_polygons_the_binner_guardrail_drops() {
    // A 4° polygon at z16 spans ~500k tiles: the binner skips it, the per-tile
    // test must still report the tile at its centre.
    let big = square_polygon(10.0, 50.0, 14.0, 54.0);
    let centre = lonlat_to_tile(12.0, 52.0, 16);
    let binned = bin_normalized_features(
        std::slice::from_ref(&big),
        &BinningOptions {
            min_zoom: 16,
            max_zoom: 16,
            max_tiles_per_feature: 4096,
        },
    );
    assert!(binned.tiles.is_empty());
    assert!(feature_touches_tile(&big, &centre));
    assert!(!feature_touches_tile(&big, &lonlat_to_tile(20.0, 52.0, 16)));
}

#[test]
fn touches_tile_agrees_with_binner() {
    // Includes a polygon crossing the antimeridian (wrapped interval).
    let features = vec![
        square_polygon(10.0, 50.0, 10.3, 50.2),
        square_polygon(179.8, -17.0, 180.0, -16.8),
        square_polygon(-180.0, -17.0, -179.8, -16.8),
        point_feature(-0.01, 0.01, "BOYSPP"),
    ];
    let binned = bin_normalized_features(
        &features,
        &BinningOptions {
            min_zoom: 9,
            max_zoom: 9,
            max_tiles_per_feature: usize::MAX,
        },
    );
    for unit in &binned.tiles {
        for (i, f) in features.iter().enumerate() {
            let expected = unit.features.iter().any(|r| r.feature_index == i);
            assert_eq!(
                feature_touches_tile(f, &unit.coordinate),
                expected,
                "{:?} f{i}",
                unit.coordinate
            );
        }
    }
}
