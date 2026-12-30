//! CM93 feature normalization.
//!
//! Takes a decoded [`cm93_decode::Cell`] plus a [`cm93_decode::Dictionary`] and
//! produces [`NormalizedFeature`]s: raw cell coordinates become geographic geometry
//! (via inverse Mercator), object types resolve to class names, and the attribute TLV
//! payload becomes typed [`Attribute`]s.
//!
//! Normalization is deliberately tolerant — out-of-range geometry indices,
//! unclosed rings, and truncated attribute payloads produce a warning and drop
//! the affected piece rather than failing the whole cell. This is where the
//! index range checks that the decoder intentionally skips finally happen.

mod attributes;
mod geometry;
pub mod opencpn;
mod types;

pub use types::{
    Attribute, AttributeValue, Geometry, GeometryType, LineString, LonLat, NormalizedFeature,
    Polygon, Position3D,
};

use cm93_decode::{Cell, Dictionary, Point2D};

use attributes::decode_attributes;
use geometry::{
    build_line_string, build_polygon, has_distinct_points, ring_is_closed, transform_point,
    transform_point3d, warn,
};

/// A feature's attributes with the values [`Options::opencpn`] gives them, but under
/// CM93's own names: for converters that do not want OpenCPN's substitutions.
pub fn feature_attributes(
    dictionary: &Dictionary,
    feature: &cm93_decode::Feature,
) -> Vec<Attribute> {
    let mut decoded = NormalizedFeature::default();
    decode_attributes(dictionary, feature, 0, &mut Vec::new(), &mut decoded, true);
    for attribute in &mut decoded.attributes {
        if let AttributeValue::Real(value) = &mut attribute.value {
            *value = opencpn::shortest_decimal(*value);
        }
    }
    decoded.attributes
}

/// Where a raw cell point lies.
pub fn position(cell: &Cell, point: Point2D) -> LonLat {
    transform_point(cell, point)
}

/// The depth in metres of a raw sounding.
pub fn sounding_depth(z: u16) -> f64 {
    geometry::sounding_depth(z)
}

/// The latest date (`YYYYMMDD`) at which a cell's data was updated or recorded.
pub fn edition_date<'a>(attributes: impl IntoIterator<Item = &'a Attribute>) -> Option<&'a str> {
    attributes
        .into_iter()
        .filter(|a| matches!(a.key.as_str(), "NMDATE" | "CPDATE" | "RECDAT"))
        .filter_map(|a| match &a.value {
            AttributeValue::String(date)
                if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) =>
            {
                Some(date.as_str())
            }
            _ => None,
        })
        .max()
}

/// Controls which fields the normalizer emits and whether geometryless features are
/// dropped.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub include_related_object_indices: bool,
    pub drop_empty_geometry: bool,
    /// Read the data the way OpenCPN does: one point per sounding with a `DEPTH` in
    /// metres, enum values kept as numbers, `COLMAR` translated to an S-57 `COLOUR`,
    /// and the class and attribute changes in [`opencpn`].
    pub opencpn: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            include_related_object_indices: true,
            drop_empty_geometry: true,
            opencpn: false,
        }
    }
}

/// The output of normalizing a cell: the features plus any per-feature warnings.
#[derive(Debug, Default, Clone)]
pub struct NormalizeResult {
    pub features: Vec<NormalizedFeature>,
    pub warnings: Vec<String>,
}

/// Normalizes decoded CM93 features.
#[derive(Debug, Clone, Default)]
pub struct FeatureNormalizer {
    options: Options,
}

impl FeatureNormalizer {
    pub fn new() -> Self {
        Self::default()
    }

    /// A normalizer with [`Options::opencpn`] on.
    pub fn opencpn() -> Self {
        Self::with_options(Options {
            opencpn: true,
            ..Options::default()
        })
    }

    pub fn with_options(options: Options) -> Self {
        FeatureNormalizer { options }
    }

    /// Normalize every feature in `cell`, resolving names/geometry/attributes
    /// against `dictionary`.
    pub fn normalize(&self, cell: &Cell, dictionary: &Dictionary) -> NormalizeResult {
        let mut result = NormalizeResult {
            features: Vec::with_capacity(cell.features.len()),
            warnings: Vec::new(),
        };

        for (feature_index, feature) in cell.features.iter().enumerate() {
            let mut normalized = NormalizedFeature {
                object_type: feature.object_type,
                class_code: (feature.object_type as i32).to_string(),
                ..NormalizedFeature::default()
            };

            let class_name = dictionary.class_name(feature.object_type as i32);
            if class_name.is_empty() {
                warn(
                    &mut result.warnings,
                    feature_index,
                    format!(
                        "Missing class name for object type {}",
                        feature.object_type as i32
                    ),
                );
            } else {
                normalized.class_name = class_name.to_string();
            }

            let geometry_kind = feature.geometry_flags & 0x0f;
            match geometry_kind {
                1 => self.build_point(
                    cell,
                    feature,
                    feature_index,
                    &mut normalized,
                    &mut result.warnings,
                ),
                2 => self.build_line(
                    cell,
                    feature,
                    feature_index,
                    &mut normalized,
                    &mut result.warnings,
                ),
                4 => self.build_poly(
                    cell,
                    feature,
                    feature_index,
                    &mut normalized,
                    &mut result.warnings,
                ),
                8 => self.build_point3d(
                    cell,
                    feature,
                    feature_index,
                    &mut normalized,
                    &mut result.warnings,
                ),
                0 => warn(
                    &mut result.warnings,
                    feature_index,
                    "Feature has unspecified geometry type",
                ),
                other => warn(
                    &mut result.warnings,
                    feature_index,
                    // Uppercase hex with a "0x" prefix.
                    format!("Unsupported geometry type flag 0x{other:X}"),
                ),
            }

            if feature.attribute_count == 0 {
                if !feature.attribute_data.is_empty() {
                    warn(
                        &mut result.warnings,
                        feature_index,
                        "Attribute payload present without attribute count; discarding bytes",
                    );
                }
            } else {
                decode_attributes(
                    dictionary,
                    feature,
                    feature_index,
                    &mut result.warnings,
                    &mut normalized,
                    self.options.opencpn,
                );
            }

            if self.options.include_related_object_indices {
                normalized.related_object_indices = feature.related_object_indices.clone();
            }

            let has_geometry = !matches!(normalized.geometry, Geometry::None);
            if !has_geometry {
                warn(
                    &mut result.warnings,
                    feature_index,
                    "No geometry produced; feature omitted",
                );
            }
            if !has_geometry && self.options.drop_empty_geometry {
                continue;
            }

            if self.options.opencpn {
                opencpn::adapt(&mut normalized);
            }
            if self.options.opencpn && geometry_kind == 8 {
                push_soundings(cell, feature, normalized, &mut result.features);
            } else {
                result.features.push(normalized);
            }
        }

        result
    }

    fn build_point(
        &self,
        cell: &Cell,
        feature: &cm93_decode::Feature,
        feature_index: usize,
        normalized: &mut NormalizedFeature,
        warnings: &mut Vec<String>,
    ) {
        let Some(point_index) = feature.point2d_index else {
            warn(warnings, feature_index, "Point geometry index is missing");
            return;
        };
        let index = point_index as usize;
        let Some(raw) = cell.point2d_records.get(index) else {
            warn(
                warnings,
                feature_index,
                format!("Point geometry index {index} out of range"),
            );
            return;
        };
        normalized.geometry = Geometry::Point(transform_point(cell, *raw));
    }

    fn build_line(
        &self,
        cell: &Cell,
        feature: &cm93_decode::Feature,
        feature_index: usize,
        normalized: &mut NormalizedFeature,
        warnings: &mut Vec<String>,
    ) {
        let Some(line) = build_line_string(cell, feature, feature_index, warnings) else {
            warn(
                warnings,
                feature_index,
                "Line feature has no usable segments",
            );
            return;
        };
        if !has_distinct_points(&line) {
            warn(
                warnings,
                feature_index,
                "Line feature lacks distinct points",
            );
            return;
        }
        normalized.geometry = Geometry::Line(line);
    }

    fn build_poly(
        &self,
        cell: &Cell,
        feature: &cm93_decode::Feature,
        feature_index: usize,
        normalized: &mut NormalizedFeature,
        warnings: &mut Vec<String>,
    ) {
        let Some(polygon) = build_polygon(cell, feature, feature_index, warnings) else {
            warn(
                warnings,
                feature_index,
                "Polygon feature has no complete rings",
            );
            return;
        };

        let mut filtered = Polygon::default();
        for ring in polygon.rings {
            if ring.points.len() < 4 {
                warn(
                    warnings,
                    feature_index,
                    "Polygon ring has fewer than four points; dropping ring",
                );
                continue;
            }
            if !ring_is_closed(&ring) {
                warn(
                    warnings,
                    feature_index,
                    "Polygon ring is not closed after processing; dropping ring",
                );
                continue;
            }
            filtered.rings.push(ring);
        }

        if filtered.rings.is_empty() {
            warn(
                warnings,
                feature_index,
                "Polygon feature has no valid rings after filtering",
            );
            return;
        }
        normalized.geometry = Geometry::Polygon(filtered);
    }

    fn build_point3d(
        &self,
        cell: &Cell,
        feature: &cm93_decode::Feature,
        feature_index: usize,
        normalized: &mut NormalizedFeature,
        warnings: &mut Vec<String>,
    ) {
        let Some(point_index) = feature.point3d_index else {
            warn(
                warnings,
                feature_index,
                "3D point geometry index is missing",
            );
            return;
        };
        let index = point_index as usize;
        let Some(record) = cell.point3d_records.get(index) else {
            warn(
                warnings,
                feature_index,
                format!("3D point geometry index {index} out of range"),
            );
            return;
        };
        let Some(first) = record.points.first() else {
            warn(warnings, feature_index, "3D point record is empty");
            return;
        };
        if record.points.len() > 1 && !self.options.opencpn {
            warn(
                warnings,
                feature_index,
                format!(
                    "3D point record {index} has {} points; using the first entry",
                    record.points.len()
                ),
            );
        }
        normalized.geometry = Geometry::Point3D(transform_point3d(cell, *first));
    }
}

/// Emit one point feature per sounding in `feature`'s group, each a copy of
/// `template` with the depth in metres as `DEPTH`.
fn push_soundings(
    cell: &Cell,
    feature: &cm93_decode::Feature,
    template: NormalizedFeature,
    features: &mut Vec<NormalizedFeature>,
) {
    let record = feature
        .point3d_index
        .and_then(|index| cell.point3d_records.get(index as usize));
    for point in record.iter().flat_map(|r| &r.points) {
        let position = transform_point3d(cell, *point);
        let mut sounding = template.clone();
        sounding.geometry = Geometry::Point(LonLat {
            lon: position.lon,
            lat: position.lat,
        });
        sounding.attributes.push(Attribute {
            key: "DEPTH".to_string(),
            value: AttributeValue::Real(position.height_m),
        });
        features.push(sounding);
    }
}
