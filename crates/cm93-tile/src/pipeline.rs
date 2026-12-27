//! Per-tile assembly: normalized features → encoded MVT `Tile`.
//!
//! Port of the per-tile encode/group/emit loop in `TilerOrchestrator`
//! (`src/cm93/tiler.cpp:~470-562`) plus the batch driver. For a tile and the
//! features binned to it, each feature's geometry is encoded, grouped by layer
//! name (sorted), and assembled into vector-tile layers.

use std::collections::BTreeMap;

use cm93_normalize::{Geometry, NormalizedFeature};

use crate::bin::{BinningOptions, bin_normalized_features};
use crate::geometry::{
    GeometryEncodingOptions, encode_line_string_geometry, encode_point_geometry,
    encode_polygon_geometry,
};
use crate::index::TileCoordinate;
use crate::layer::{TileLayerFeature, build_tile_layer, to_tile_geometry_type};
use crate::layer_map::determine_layer_name;
use crate::vector_tile::Tile;

/// Options for tiling a set of features: zoom range, per-feature guardrail,
/// extent, and whether to emit tiles with no surviving features.
/// Default uses each field's own `Default` (binning min_zoom 6 / max_zoom 14,
/// extent 4096, emit_empty_tiles false).
#[derive(Debug, Clone, Copy, Default)]
pub struct TileOptions {
    pub binning: BinningOptions,
    pub encoding: GeometryEncodingOptions,
    pub emit_empty_tiles: bool,
}

/// A rendered tile: its coordinate and the encoded vector-tile message.
#[derive(Debug, Clone)]
pub struct RenderedTile {
    pub coordinate: TileCoordinate,
    pub tile: Tile,
}

fn geometry_supported(geometry: &Geometry) -> bool {
    !matches!(geometry, Geometry::None)
}

fn geometry_is_empty(feature: &NormalizedFeature) -> bool {
    match &feature.geometry {
        Geometry::None => true,
        Geometry::Point3D(_) | Geometry::Point(_) => false,
        Geometry::Line(line) => line.points.is_empty(),
        Geometry::Polygon(polygon) => {
            polygon.rings.is_empty() || polygon.rings.iter().all(|r| r.points.is_empty())
        }
    }
}

/// Encode a single tile's features into a `Tile`, or `None` when the tile has
/// no surviving features and `emit_empty_tiles` is false. `features` yields
/// `(feature_index, feature)` pairs; the index becomes the MVT feature id and
/// labels warnings. `warn` receives per-feature diagnostics.
pub fn encode_tile<'a>(
    coordinate: TileCoordinate,
    features: impl IntoIterator<Item = (usize, &'a NormalizedFeature)>,
    options: &TileOptions,
    mut warn: impl FnMut(&str),
) -> Option<RenderedTile> {
    // Group encoded features by layer name; BTreeMap gives sorted, deterministic
    // layer order matching the C++ std::map.
    let mut layers: BTreeMap<String, Vec<TileLayerFeature>> = BTreeMap::new();

    for (feature_index, feature) in features {
        if !geometry_supported(&feature.geometry) {
            warn(&format!(
                "Feature {feature_index}: uses unsupported geometry type"
            ));
            continue;
        }
        if geometry_is_empty(feature) {
            warn(&format!(
                "Feature {feature_index}: has empty geometry; skipping"
            ));
            continue;
        }

        let encoding = match &feature.geometry {
            Geometry::Point(p) => encode_point_geometry(&coordinate, p, &options.encoding),
            // 3D points encode as their surface position (height is an attribute).
            Geometry::Point3D(p3) => {
                let p = cm93_normalize::LonLat {
                    lon: p3.lon,
                    lat: p3.lat,
                };
                encode_point_geometry(&coordinate, &p, &options.encoding)
            }
            Geometry::Line(line) => {
                encode_line_string_geometry(&coordinate, line, &options.encoding)
            }
            Geometry::Polygon(polygon) => {
                encode_polygon_geometry(&coordinate, polygon, &options.encoding)
            }
            Geometry::None => continue,
        };

        for w in &encoding.warnings {
            warn(&format!("Feature {feature_index}: {w}"));
        }

        if encoding.geometry.is_degenerate
            || encoding.geometry.is_empty
            || encoding.geometry.commands.is_empty()
        {
            warn(&format!(
                "Feature {feature_index}: geometry collapsed during encoding; skipping"
            ));
            continue;
        }

        let layer_name = determine_layer_name(feature);
        layers
            .entry(layer_name)
            .or_default()
            .push(TileLayerFeature {
                source_index: feature_index,
                geometry_type: to_tile_geometry_type(&feature.geometry),
                attributes: &feature.attributes,
                geometry_commands: encoding.geometry.commands,
                geometry_is_empty: encoding.geometry.is_empty,
                geometry_is_degenerate: encoding.geometry.is_degenerate,
            });
    }

    layers.retain(|_, v| !v.is_empty());
    if layers.is_empty() && !options.emit_empty_tiles {
        return None;
    }

    let extent = options.encoding.quantization.extent;
    let mut tile = Tile::default();
    for (layer_name, layer_features) in &layers {
        build_tile_layer(&mut tile, extent, layer_name, layer_features, &mut warn);
    }

    Some(RenderedTile { coordinate, tile })
}

/// Bin and render an entire set of normalized features into tiles across the
/// configured zoom range. This is the batch path, byte-matched to the C++; the
/// server uses [`crate::encode_chart_tile`].
pub fn tile_features(
    features: &[NormalizedFeature],
    options: &TileOptions,
) -> (Vec<RenderedTile>, Vec<String>) {
    let mut warnings = Vec::new();
    let binning = bin_normalized_features(features, &options.binning);
    warnings.extend(binning.warnings);

    let mut tiles = Vec::new();
    for unit in &binning.tiles {
        let unit_features = unit
            .features
            .iter()
            .map(|r| (r.feature_index, &features[r.feature_index]));
        if let Some(rendered) = encode_tile(unit.coordinate, unit_features, options, |w| {
            warnings.push(w.to_string())
        }) {
            tiles.push(rendered);
        }
    }

    (tiles, warnings)
}
