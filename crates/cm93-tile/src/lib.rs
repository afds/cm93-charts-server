//! CM93 tiling: normalized features → Mapbox Vector Tiles.
//!
//! Rust port of the C++ tiling stage (`binning.cpp`, `quantization.cpp`,
//! `tile_index.cpp`, `geometry_encoder.cpp`, `tile_layer_builder.cpp`, and the
//! per-tile assembly in `tiler.cpp`). Given a set of [`cm93_normalize::
//! NormalizedFeature`]s it bins them to tiles across a zoom range, quantizes
//! and encodes geometry into MVT command streams, groups features into layers,
//! and produces protobuf [`Tile`](vector_tile::Tile) messages.
//!
//! The MVT protobuf schema is hand-written prost (see [`vector_tile`]) matching
//! `proto/vector_tile.proto`, so encoded tiles are byte-comparable with the C++
//! output.

pub mod bin;
pub mod chart;
pub mod geometry;
pub mod index;
pub mod layer;
pub mod layer_map;
pub mod pipeline;
pub mod quantize;
pub mod vector_tile;

pub use bin::{
    BinningOptions, BinningResult, FeatureReference, TileWorkUnit, bin_normalized_features,
};
pub use chart::{ChartFeature, encode_chart_tile};
pub use geometry::{
    EncodedGeometry, GeometryEncodingOptions, GeometryEncodingResult, encode_line_string_geometry,
    encode_point_geometry, encode_polygon_geometry,
};
pub use index::{
    GeoBounds, TileCoordinate, TileRange, lonlat_to_tile, tile_bounds, tile_range_for_bounds,
};
pub use layer::{TileLayerFeature, build_tile_layer};
pub use layer_map::determine_layer_name;
pub use pipeline::{RenderedTile, TileOptions, encode_tile, tile_features};
pub use quantize::{
    QuantizationOptions, QuantizedLineString, QuantizedPoint, QuantizedPolygon,
    quantize_line_string, quantize_lonlat, quantize_polygon,
};
pub use vector_tile::Tile;
