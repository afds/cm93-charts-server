//! Normalized feature data structures.
//!
//! Port of `include/cm93/normalized_feature.h`. These are the geographic,
//! dictionary-resolved features the tiler consumes — distinct from the raw
//! decoded [`cm93_decode::Feature`] records.

/// Geographic coordinate in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LonLat {
    pub lon: f64,
    pub lat: f64,
}

/// Geographic position with height in meters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position3D {
    pub lon: f64,
    pub lat: f64,
    pub height_m: f64,
}

/// Ordered list of positions describing a polyline (also used for polygon rings).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineString {
    pub points: Vec<LonLat>,
}

/// Polygon geometry modeled as rings; the first ring is the exterior.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Polygon {
    pub rings: Vec<LineString>,
}

/// Normalized geometry classification, with sentinels for missing/unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeometryType {
    None,
    Point,
    LineString,
    Polygon,
    Point3D,
    Unknown,
}

/// Variant geometry representation. `None` carries no payload.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Geometry {
    #[default]
    None,
    Point(LonLat),
    Line(LineString),
    Polygon(Polygon),
    Point3D(Position3D),
}

/// A typed attribute value. Mirrors the C++ `AttributeValue` variant plus its
/// `AttributeKind` tag (the kind is implied by the Rust enum variant).
#[derive(Debug, Clone, PartialEq)]
pub enum AttributeValue {
    Integer(i64),
    Real(f64),
    String(String),
    Boolean(bool),
    Binary(Vec<u8>),
}

/// A typed attribute attached to a normalized feature.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub key: String,
    pub value: AttributeValue,
}

/// Normalized representation of a CM93 feature.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NormalizedFeature {
    pub object_type: u8,
    pub class_code: String,
    pub class_name: String,
    pub geometry: Geometry,
    pub attributes: Vec<Attribute>,
    pub related_object_indices: Vec<u16>,
}

impl NormalizedFeature {
    /// The classification tag for this feature's geometry.
    pub fn geometry_type(&self) -> GeometryType {
        match self.geometry {
            Geometry::None => GeometryType::None,
            Geometry::Point(_) => GeometryType::Point,
            Geometry::Line(_) => GeometryType::LineString,
            Geometry::Polygon(_) => GeometryType::Polygon,
            Geometry::Point3D(_) => GeometryType::Point3D,
        }
    }
}
