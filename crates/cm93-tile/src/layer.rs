//! Vector-tile layer assembly.
//!
//! Port of `src/cm93/tile_layer_builder.cpp`. Builds one `vector_tile` layer
//! from a set of encoded features, deduplicating attribute keys and values into
//! the layer's pools (so repeated attributes share a tag index) exactly as the
//! C++ does. Feature insertion order, key/value pool order, and tag indices all
//! match the C++ for byte-level parity.

use std::collections::HashMap;

use cm93_normalize::{AttributeValue, Geometry, NormalizedFeature};

use crate::vector_tile::{Tile, tile};

/// An encoded feature ready to place into a layer: the normalized feature (for
/// its attributes + geometry type) plus the geometry command stream.
#[derive(Debug, Clone)]
pub struct TileLayerFeature {
    pub source_index: usize,
    pub feature: NormalizedFeature,
    pub geometry_commands: Vec<u32>,
    pub geometry_is_empty: bool,
    pub geometry_is_degenerate: bool,
}

fn to_tile_geometry_type(geometry: &Geometry) -> tile::GeomType {
    match geometry {
        Geometry::Point(_) | Geometry::Point3D(_) => tile::GeomType::Point,
        Geometry::Line(_) => tile::GeomType::Linestring,
        Geometry::Polygon(_) => tile::GeomType::Polygon,
        Geometry::None => tile::GeomType::Unknown,
    }
}

/// A hashable key identifying a distinct attribute value, mirroring the C++
/// `ValueKey` (a discriminator plus a numeric or text payload). Floats are
/// keyed by their bit pattern so `NaN`/`-0.0` dedup the same way memcpy does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ValueKey {
    Int(i64),
    Double(u64),
    Str(String),
    Bool(bool),
    Bytes(Vec<u8>),
}

fn make_value_key(value: &AttributeValue) -> ValueKey {
    match value {
        AttributeValue::Integer(v) => ValueKey::Int(*v),
        AttributeValue::Real(v) => ValueKey::Double(v.to_bits()),
        AttributeValue::String(v) => ValueKey::Str(v.clone()),
        AttributeValue::Boolean(v) => ValueKey::Bool(*v),
        AttributeValue::Binary(v) => ValueKey::Bytes(v.clone()),
    }
}

fn make_tile_value(value: &AttributeValue) -> tile::Value {
    let mut out = tile::Value::default();
    match value {
        AttributeValue::Integer(v) => out.int_value = Some(*v),
        AttributeValue::Real(v) => out.double_value = Some(*v),
        AttributeValue::String(v) => out.string_value = Some(v.clone()),
        AttributeValue::Boolean(v) => out.bool_value = Some(*v),
        AttributeValue::Binary(v) => out.bytes_value = Some(v.clone()),
    }
    out
}

/// Build one layer onto `tile` from `features`. Skipped features (empty,
/// degenerate, or unsupported geometry) invoke `on_warning`. Returns the number
/// of features emitted.
pub fn build_tile_layer(
    tile: &mut Tile,
    extent: u32,
    layer_name: &str,
    features: &[TileLayerFeature],
    mut on_warning: impl FnMut(&str),
) -> usize {
    let mut layer = tile::Layer {
        version: 2,
        name: layer_name.to_string(),
        extent: Some(extent),
        ..tile::Layer::default()
    };

    let mut key_index: HashMap<String, u32> = HashMap::new();
    let mut value_index: HashMap<ValueKey, u32> = HashMap::new();

    let mut emitted = 0usize;
    for entry in features {
        if entry.geometry_commands.is_empty()
            || entry.geometry_is_degenerate
            || entry.geometry_is_empty
        {
            on_warning(&format!(
                "Feature index {} geometry collapsed or empty during encoding; skipping",
                entry.source_index
            ));
            continue;
        }

        let geom_type = to_tile_geometry_type(&entry.feature.geometry);
        if geom_type == tile::GeomType::Unknown {
            on_warning(&format!(
                "Feature index {} geometry type unsupported by vector tile encoding; skipping",
                entry.source_index
            ));
            continue;
        }

        let mut feature = tile::Feature {
            id: Some(entry.source_index as u64),
            r#type: Some(geom_type as i32),
            ..tile::Feature::default()
        };

        for attribute in &entry.feature.attributes {
            if attribute.key.is_empty() {
                continue;
            }

            // Look up or insert the key.
            let key_idx = match key_index.get(&attribute.key) {
                Some(&idx) => idx,
                None => {
                    let idx = layer.keys.len() as u32;
                    layer.keys.push(attribute.key.clone());
                    key_index.insert(attribute.key.clone(), idx);
                    idx
                }
            };

            // Look up or insert the value.
            let vk = make_value_key(&attribute.value);
            let value_idx = match value_index.get(&vk) {
                Some(&idx) => idx,
                None => {
                    let idx = layer.values.len() as u32;
                    layer.values.push(make_tile_value(&attribute.value));
                    value_index.insert(vk, idx);
                    idx
                }
            };

            feature.tags.push(key_idx);
            feature.tags.push(value_idx);
        }

        feature.geometry = entry.geometry_commands.clone();
        layer.features.push(feature);
        emitted += 1;
    }

    tile.layers.push(layer);
    emitted
}
