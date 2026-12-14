//! Decoded CM93 cell data structures.
//!
//! Port of `include/cm93/cell.h`. Field names and the header layout mirror the
//! C++ exactly so the porting map in the design doc stays valid. The `m_NN`
//! fields are named after their byte offset in the CM93 header, matching the
//! C++ and OpenCPN convention for fields whose meaning is unknown.

/// A 2D vector-record point in raw cell coordinates (0..=65535 on each axis).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Point2D {
    pub x: u16,
    pub y: u16,
}

/// A 3D (sounding) point in raw cell coordinates plus a depth `z`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Point3D {
    pub x: u16,
    pub y: u16,
    pub z: u16,
}

/// CM93 cell header. Mirrors `cm93::Header`; the `usn_*` counts drive how many
/// records of each kind follow the header.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Header {
    pub lon_min: f64,
    pub lat_min: f64,
    pub lon_max: f64,
    pub lat_max: f64,
    pub easting_min: f64,
    pub northing_min: f64,
    pub easting_max: f64,
    pub northing_max: f64,
    pub usn_vector_records: u16,
    pub n_vector_record_points: i32,
    pub m_46: i32,
    pub m_4a: i32,
    pub usn_point3d_records: u16,
    pub m_50: i32,
    pub m_54: i32,
    pub usn_point2d_records: u16,
    pub m_5a: u16,
    pub m_5c: u16,
    pub usn_feature_records: u16,
    pub m_60: i32,
    pub m_64: i32,
    pub m_68: u16,
    pub m_6a: u16,
    pub m_6c: u16,
    pub m_nrelated_object_pointers: i32,
    pub m_72: i32,
    pub m_76: u16,
    pub m_78: i32,
    pub m_7c: i32,
}

/// Axis-aligned bounds of a vector record, in raw cell coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoundingBox {
    pub x_min: u16,
    pub y_min: u16,
    pub x_max: u16,
    pub y_max: u16,
}

/// A polyline vector record: a sequence of 2D points plus their bounds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VectorRecord {
    pub index: u16,
    pub points: Vec<Point2D>,
    pub bounds: BoundingBox,
}

/// A 3D point record (a group of soundings sharing one record index).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point3DRecord {
    pub points: Vec<Point3D>,
}

/// A reference from a feature to a vector record, with the high-bit
/// segment-usage flags (`raw_index >> 13`) preserved separately from the
/// 13-bit record index (`raw_index & 0x1fff`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FeatureGeometryRef {
    pub record_index: u16,
    pub segment_usage: u8,
}

/// A decoded feature record. The geometry kind is determined by
/// `geometry_flags & 0x0f`; attribute payload bytes are kept raw here and
/// decoded downstream by the normalizer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Feature {
    pub object_type: u8,
    pub geometry_flags: u8,
    pub geometry_refs: Vec<FeatureGeometryRef>,
    pub point2d_index: Option<u16>,
    pub point3d_index: Option<u16>,
    pub related_object_indices: Vec<u16>,
    pub extended_related_object_word: Option<u16>,
    pub attribute_count: u8,
    pub attribute_data: Vec<u8>,
}

/// A fully decoded CM93 cell: header, coordinate transform, all record tables,
/// and the feature list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cell {
    pub header: Header,
    pub transform_x_rate: f64,
    pub transform_y_rate: f64,
    pub transform_x_origin: f64,
    pub transform_y_origin: f64,
    pub min_lat: f64,
    pub min_lon: f64,
    pub vector_records: Vec<VectorRecord>,
    pub point2d_records: Vec<Point2D>,
    pub point3d_records: Vec<Point3DRecord>,
    pub features: Vec<Feature>,
}
