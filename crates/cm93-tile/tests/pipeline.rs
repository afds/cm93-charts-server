//! Integration tests for the tiling pipeline on synthetic features.

use cm93_normalize::{Geometry, LineString, LonLat, NormalizedFeature, Polygon};
use cm93_tile::{
    BinningOptions, TileCoordinate, TileOptions, bin_normalized_features, encode_tile,
    tile_features,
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
