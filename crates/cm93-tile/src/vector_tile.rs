//! Mapbox Vector Tile protobuf message types.
//!
//! Hand-written `prost` structs matching `proto/vector_tile.proto` (proto2,
//! the Mapbox vector-tile spec v2). Hand-writing avoids a `build.rs`/`protoc`
//! build dependency; the schema is tiny and frozen. Field numbers and the
//! POINT/LINESTRING/POLYGON geometry-type enum values match the spec exactly.

use prost::Message;

/// A vector tile: a list of layers. (`vector_tile.Tile`)
#[derive(Clone, PartialEq, Message)]
pub struct Tile {
    #[prost(message, repeated, tag = "3")]
    pub layers: Vec<tile::Layer>,
}

pub mod tile {
    use super::*;

    /// Geometry type tag for a feature. Matches `Tile.GeomType`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ::prost::Enumeration)]
    #[repr(i32)]
    pub enum GeomType {
        Unknown = 0,
        Point = 1,
        Linestring = 2,
        Polygon = 3,
    }

    /// A typed attribute value. Exactly one field is set. (`Tile.Value`)
    #[derive(Clone, PartialEq, Message)]
    pub struct Value {
        #[prost(string, optional, tag = "1")]
        pub string_value: Option<String>,
        #[prost(float, optional, tag = "2")]
        pub float_value: Option<f32>,
        #[prost(double, optional, tag = "3")]
        pub double_value: Option<f64>,
        #[prost(int64, optional, tag = "4")]
        pub int_value: Option<i64>,
        #[prost(uint64, optional, tag = "5")]
        pub uint_value: Option<u64>,
        #[prost(sint64, optional, tag = "6")]
        pub sint_value: Option<i64>,
        #[prost(bool, optional, tag = "7")]
        pub bool_value: Option<bool>,
        #[prost(bytes = "vec", optional, tag = "8")]
        pub bytes_value: Option<Vec<u8>>,
    }

    /// A feature: an id, packed tag indices, a geometry type, and packed
    /// geometry commands. (`Tile.Feature`)
    #[derive(Clone, PartialEq, Message)]
    pub struct Feature {
        #[prost(uint64, optional, tag = "1", default = "0")]
        pub id: Option<u64>,
        #[prost(uint32, repeated, tag = "2")]
        pub tags: Vec<u32>,
        #[prost(enumeration = "GeomType", optional, tag = "3", default = "Unknown")]
        pub r#type: Option<i32>,
        #[prost(uint32, repeated, tag = "4")]
        pub geometry: Vec<u32>,
    }

    /// A layer: version, name, features, and the deduplicated key/value pools
    /// the feature tags index into. (`Tile.Layer`)
    #[derive(Clone, PartialEq, Message)]
    pub struct Layer {
        #[prost(uint32, required, tag = "15", default = "1")]
        pub version: u32,
        #[prost(string, required, tag = "1")]
        pub name: String,
        #[prost(message, repeated, tag = "2")]
        pub features: Vec<Feature>,
        #[prost(string, repeated, tag = "3")]
        pub keys: Vec<String>,
        #[prost(message, repeated, tag = "4")]
        pub values: Vec<Value>,
        #[prost(uint32, optional, tag = "5", default = "4096")]
        pub extent: Option<u32>,
    }
}

impl Tile {
    /// Serialize this tile to protobuf bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.encode_to_vec()
    }
}
