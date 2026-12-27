//! Unit tests for the normalizer, built on synthetic cells (no chart data
//! needed). These pin the geometry transform, classification, and attribute
//! TLV decoding behavior that the real-data parity harness exercises in bulk.

use cm93_decode::{
    Cell, Dictionary, Feature, FeatureGeometryRef, Point2D, Point3D, Point3DRecord, VectorRecord,
};
use cm93_normalize::{Attribute, AttributeValue, FeatureNormalizer, Geometry, GeometryType};

/// A cell with a simple identity-ish transform so raw coordinates map to
/// predictable lon/lat. Origin 0, rate chosen so x/y of 0 → (0,0).
fn unit_cell() -> Cell {
    Cell {
        transform_x_rate: 1000.0,
        transform_y_rate: 1000.0,
        transform_x_origin: 0.0,
        transform_y_origin: 0.0,
        ..Cell::default()
    }
}

#[test]
fn point_feature_normalizes_to_point_geometry() {
    let mut cell = unit_cell();
    cell.point2d_records.push(Point2D { x: 0, y: 0 });

    let feature = Feature {
        object_type: 42,
        geometry_flags: 0x01, // point
        point2d_index: Some(0),
        ..Feature::default()
    };
    cell.features.push(feature);

    let result = FeatureNormalizer::new().normalize(&cell, &Dictionary::default());
    assert_eq!(result.features.len(), 1);
    let f = &result.features[0];
    assert_eq!(f.geometry_type(), GeometryType::Point);
    if let Geometry::Point(p) = f.geometry {
        // x=0,y=0 → easting/northing 0 → lon 0, lat 0.
        assert!(p.lon.abs() < 1e-9);
        assert!(p.lat.abs() < 1e-9);
    } else {
        panic!("expected point geometry");
    }
}

#[test]
fn missing_point_index_drops_feature_with_warning() {
    let mut cell = unit_cell();
    cell.features.push(Feature {
        object_type: 1,
        geometry_flags: 0x01,
        point2d_index: None,
        ..Feature::default()
    });

    let result = FeatureNormalizer::new().normalize(&cell, &Dictionary::default());
    assert!(
        result.features.is_empty(),
        "geometryless feature dropped by default"
    );
    assert!(
        result
            .warnings
            .iter()
            .any(|w| w.contains("Point geometry index is missing"))
    );
    assert!(
        result
            .warnings
            .iter()
            .any(|w| w.contains("No geometry produced"))
    );
}

#[test]
fn out_of_range_point_index_is_dropped() {
    let mut cell = unit_cell();
    cell.features.push(Feature {
        object_type: 1,
        geometry_flags: 0x01,
        point2d_index: Some(99),
        ..Feature::default()
    });
    let result = FeatureNormalizer::new().normalize(&cell, &Dictionary::default());
    assert!(result.features.is_empty());
    assert!(result.warnings.iter().any(|w| w.contains("out of range")));
}

#[test]
fn line_feature_assembles_from_vector_record() {
    let mut cell = unit_cell();
    cell.vector_records.push(VectorRecord {
        index: 0,
        points: vec![
            Point2D { x: 0, y: 0 },
            Point2D { x: 10, y: 10 },
            Point2D { x: 20, y: 5 },
        ],
        ..VectorRecord::default()
    });
    cell.features.push(Feature {
        object_type: 5,
        geometry_flags: 0x02, // line
        geometry_refs: vec![FeatureGeometryRef {
            record_index: 0,
            segment_usage: 0,
        }],
        ..Feature::default()
    });

    let result = FeatureNormalizer::new().normalize(&cell, &Dictionary::default());
    assert_eq!(result.features.len(), 1);
    assert_eq!(result.features[0].geometry_type(), GeometryType::LineString);
    if let Geometry::Line(l) = &result.features[0].geometry {
        assert_eq!(l.points.len(), 3);
    } else {
        panic!("expected line");
    }
}

#[test]
fn closed_ring_normalizes_to_polygon() {
    let mut cell = unit_cell();
    // A 4-corner square that returns to its start → a closed ring.
    cell.vector_records.push(VectorRecord {
        index: 0,
        points: vec![
            Point2D { x: 0, y: 0 },
            Point2D { x: 0, y: 10 },
            Point2D { x: 10, y: 10 },
            Point2D { x: 10, y: 0 },
            Point2D { x: 0, y: 0 },
        ],
        ..VectorRecord::default()
    });
    cell.features.push(Feature {
        object_type: 9,
        geometry_flags: 0x04, // polygon
        geometry_refs: vec![FeatureGeometryRef {
            record_index: 0,
            segment_usage: 0,
        }],
        ..Feature::default()
    });

    let result = FeatureNormalizer::new().normalize(&cell, &Dictionary::default());
    assert_eq!(result.features.len(), 1);
    assert_eq!(result.features[0].geometry_type(), GeometryType::Polygon);
    if let Geometry::Polygon(p) = &result.features[0].geometry {
        assert_eq!(p.rings.len(), 1);
        assert_eq!(p.rings[0].points.len(), 5);
    } else {
        panic!("expected polygon");
    }
}

#[test]
fn point3d_decodes_height() {
    let mut cell = unit_cell();
    cell.point3d_records.push(Point3DRecord {
        points: vec![Point3D { x: 0, y: 0, z: 100 }],
    });
    cell.features.push(Feature {
        object_type: 3,
        geometry_flags: 0x08, // 3D point
        point3d_index: Some(0),
        ..Feature::default()
    });

    let result = FeatureNormalizer::new().normalize(&cell, &Dictionary::default());
    assert_eq!(result.features.len(), 1);
    if let Geometry::Point3D(p) = result.features[0].geometry {
        // z=100 < 12000 special offset → meters = 100/10 = 10.0
        assert!((p.height_m - 10.0).abs() < 1e-9);
    } else {
        panic!("expected 3D point");
    }
}

#[test]
fn boolean_attribute_decodes() {
    // Dictionary defining attribute id 5 as type ABYTE ('B') named FLAG.
    let dir = std::env::temp_dir().join("cm93-norm-attr-bool");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("CM93OBJ.DIC"), "DEPARE|42|A|1|x\n").unwrap();
    std::fs::write(dir.join("CM93ATTR.DIC"), "FLAG|5|ABYTE|\n").unwrap();
    let mut dict = Dictionary::default();
    assert!(dict.load(&dir));

    let mut cell = unit_cell();
    cell.point2d_records.push(Point2D { x: 0, y: 0 });
    cell.features.push(Feature {
        object_type: 42,
        geometry_flags: 0x01,
        point2d_index: Some(0),
        attribute_count: 1,
        // id=5, value=1 (true)
        attribute_data: vec![5, 1],
        ..Feature::default()
    });

    let result = FeatureNormalizer::new().normalize(&cell, &dict);
    let f = &result.features[0];
    assert_eq!(f.attributes.len(), 1);
    assert_eq!(f.attributes[0].key, "FLAG");
    assert_eq!(f.attributes[0].value, AttributeValue::Boolean(true));
}

#[test]
fn unnamed_attribute_gets_attr_prefix_key() {
    let mut cell = unit_cell();
    cell.point2d_records.push(Point2D { x: 0, y: 0 });
    cell.features.push(Feature {
        object_type: 1,
        geometry_flags: 0x01,
        point2d_index: Some(0),
        attribute_count: 1,
        // id=200 (undefined → '?' type → binary fallback)
        attribute_data: vec![200, 0xAA, 0xBB],
        ..Feature::default()
    });

    let result = FeatureNormalizer::new().normalize(&cell, &Dictionary::default());
    let f = &result.features[0];
    assert_eq!(f.attributes.len(), 1);
    assert_eq!(f.attributes[0].key, "ATTR_200");
    assert_eq!(
        f.attributes[0].value,
        AttributeValue::Binary(vec![0xAA, 0xBB])
    );
}

/// Normalize one point feature carrying `attribute_data` in OpenCPN mode.
fn opencpn_attributes(name: &str, dic: &str, attribute_data: Vec<u8>) -> Vec<Attribute> {
    let dir = std::env::temp_dir().join(format!("cm93-norm-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("CM93OBJ.DIC"), "BOYLAT|42|P|1|x\n").unwrap();
    std::fs::write(dir.join("CM93ATTR.DIC"), dic).unwrap();
    let mut dict = Dictionary::default();
    assert!(dict.load(&dir));
    std::fs::remove_dir_all(&dir).unwrap();

    let mut cell = unit_cell();
    cell.point2d_records.push(Point2D { x: 0, y: 0 });
    cell.features.push(Feature {
        object_type: 42,
        geometry_flags: 0x01,
        point2d_index: Some(0),
        attribute_count: 1,
        attribute_data,
        ..Feature::default()
    });
    let mut result = FeatureNormalizer::opencpn().normalize(&cell, &dict);
    result.features.remove(0).attributes
}

#[test]
fn opencpn_sounding_group_yields_one_point_per_sounding() {
    let mut cell = unit_cell();
    cell.point3d_records.push(Point3DRecord {
        points: vec![
            Point3D { x: 0, y: 0, z: 37 },
            Point3D { x: 10, y: 0, z: 5 },
            // At or above 12000 the depth is whole metres.
            Point3D {
                x: 20,
                y: 0,
                z: 12_450,
            },
        ],
    });
    cell.features.push(Feature {
        object_type: 3,
        geometry_flags: 0x08,
        point3d_index: Some(0),
        ..Feature::default()
    });

    let features = FeatureNormalizer::opencpn()
        .normalize(&cell, &Dictionary::default())
        .features;

    let depths: Vec<_> = features.iter().map(|f| &f.attributes[0]).collect();
    assert!(depths.iter().all(|a| a.key == "DEPTH"));
    assert_eq!(
        depths.iter().map(|a| &a.value).collect::<Vec<_>>(),
        [
            &AttributeValue::Real(3.7),
            &AttributeValue::Real(0.5),
            &AttributeValue::Real(450.0),
        ]
    );
    let lons: Vec<f64> = features
        .iter()
        .map(|f| match f.geometry {
            Geometry::Point(p) => p.lon,
            _ => panic!("expected a point"),
        })
        .collect();
    assert!(lons[0] < lons[1] && lons[1] < lons[2]);
}

#[test]
fn opencpn_enum_value_one_stays_a_number() {
    let attributes = opencpn_attributes("enum", "CATLAM|24|aBYTE|1|4\n", vec![24, 1]);
    assert_eq!(attributes[0].value, AttributeValue::Integer(1));
}

#[test]
fn opencpn_colmar_becomes_s57_colour() {
    // CM93 COLMAR 1 is green, 3 is red, 8 is black/yellow/black.
    for (colmar, colour) in [(1, "4"), (3, "3"), (8, "2,6,2")] {
        let attributes = opencpn_attributes("colmar", "COLMAR|60|aBYTE|1|18\n", vec![60, colmar]);
        assert_eq!(attributes[0].key, "COLOUR");
        assert_eq!(attributes[0].value, AttributeValue::String(colour.into()));
    }
}

#[test]
fn opencpn_word10_is_unsigned() {
    // 40000 / 10 = 4000 m; read as signed it would be negative.
    let [lo, hi] = 40_000u16.to_le_bytes();
    let attributes = opencpn_attributes("word", "VALSOU|116|aWORD10\n", vec![116, lo, hi]);
    assert_eq!(attributes[0].value, AttributeValue::Real(4000.0));
}
