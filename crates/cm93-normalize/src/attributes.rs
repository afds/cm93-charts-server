//! Attribute payload decoder.
//!
//! Port of `decode_attributes` in `src/cm93/normalizer.cpp`. A feature's
//! attribute payload is a flat TLV stream: each entry is a 1-byte attribute id
//! followed by a value whose width/encoding is determined by the attribute's
//! type code in the dictionary (`B`/`I`/`G`/`W`/`R`/`S`/`C`/`L`). Decoding is
//! tolerant: on truncation or an unknown type it records a warning and stops,
//! keeping the attributes decoded so far.

use cm93_decode::{Dictionary, Feature};

use crate::geometry::warn;
use crate::types::{Attribute, AttributeValue, NormalizedFeature};

/// A forward-only reader over an attribute payload.
struct AttributeCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> AttributeCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        AttributeCursor { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn ensure(&self, bytes: usize) -> bool {
        self.remaining() >= bytes
    }

    /// Bytes from the cursor forward (the C++ `ptr()` view).
    fn rest(&self) -> &[u8] {
        &self.data[self.pos..]
    }

    /// Advance by `bytes`, saturating at the end (mirrors the C++ `advance`,
    /// which clamps when `bytes >= remaining`).
    fn advance(&mut self, bytes: usize) {
        if bytes >= self.remaining() {
            self.pos = self.data.len();
        } else {
            self.pos += bytes;
        }
    }
}

/// Attribute key: the dictionary name, or `ATTR_<id>` when unnamed.
fn make_attribute_key(id: u8, name: &str) -> String {
    if !name.is_empty() {
        name.to_string()
    } else {
        format!("ATTR_{}", id as i32)
    }
}

/// Read a NUL-terminated string from the cursor. On a missing terminator,
/// consume the rest and warn. Mirrors `read_c_string`.
fn read_c_string(
    cursor: &mut AttributeCursor,
    feature_index: usize,
    warnings: &mut Vec<String>,
    context: &str,
) -> Option<String> {
    if cursor.remaining() == 0 {
        warn(
            warnings,
            feature_index,
            format!("{context} has no remaining bytes"),
        );
        return None;
    }

    let rest = cursor.rest();
    match rest.iter().position(|&b| b == 0) {
        Some(nul) => {
            let value = String::from_utf8_lossy(&rest[..nul]).into_owned();
            cursor.advance(nul + 1);
            Some(value)
        }
        None => {
            let value = String::from_utf8_lossy(rest).into_owned();
            cursor.advance(rest.len());
            warn(
                warnings,
                feature_index,
                format!("{context} missing null terminator; consumed remaining attribute bytes"),
            );
            Some(value)
        }
    }
}

/// The S-57 `COLOUR` list for a CM93 `COLMAR` code, as in OpenCPN's
/// `translate_colmar`.
fn colmar_to_colour(code: u8) -> Option<&'static str> {
    Some(match code {
        1 => "4",      // green
        2 => "2",      // black
        3 => "3",      // red
        4 => "6",      // yellow
        5 => "1",      // white
        6 => "11",     // orange
        7 => "2,6",    // black/yellow
        8 => "2,6,2",  // black/yellow/black
        9 => "6,2",    // yellow/black
        10 => "6,2,6", // yellow/black/yellow
        11 => "3,1",   // red/white
        12 => "4,3,4", // green/red/green
        13 => "3,4,3", // red/green/red
        14 => "2,3,2", // black/red/black
        15 => "6,3,6", // yellow/red/yellow
        16 => "4,3",   // green/red
        17 => "3,4",   // red/green
        18 => "4,1",   // green/white
        _ => return None,
    })
}

/// Decode a feature's attribute payload into `normalized.attributes`.
/// `opencpn` is [`crate::Options::opencpn`].
pub(crate) fn decode_attributes(
    dictionary: &Dictionary,
    feature: &Feature,
    feature_index: usize,
    warnings: &mut Vec<String>,
    normalized: &mut NormalizedFeature,
    opencpn: bool,
) {
    if feature.attribute_count == 0 {
        return;
    }

    let mut cursor = AttributeCursor::new(&feature.attribute_data);

    for attribute_index in 0..feature.attribute_count {
        if !cursor.ensure(1) {
            warn(
                warnings,
                feature_index,
                format!(
                    "Attribute entry {} truncated before identifier; aborting attribute decoding",
                    attribute_index as i32
                ),
            );
            return;
        }

        let attribute_id = cursor.rest()[0];
        cursor.advance(1);

        let type_code = dictionary.attribute_type(attribute_id as i32);
        let attribute_key =
            make_attribute_key(attribute_id, dictionary.attribute_name(attribute_id as i32));

        // Returns false (and warns) when fewer than `bytes` remain.
        macro_rules! ensure_bytes {
            ($bytes:expr, $desc:expr) => {{
                if !cursor.ensure($bytes) {
                    warn(
                        warnings,
                        feature_index,
                        format!(
                            "Attribute {} truncated reading {}; aborting attribute decoding",
                            attribute_id as i32, $desc
                        ),
                    );
                    return;
                }
            }};
        }

        match type_code {
            'B' => {
                ensure_bytes!(1, "boolean value");
                let raw = cursor.rest()[0];
                cursor.advance(1);
                if opencpn && attribute_key == "COLMAR" {
                    // No colour is safer than a wrong one for an unknown code.
                    if let Some(colour) = colmar_to_colour(raw) {
                        normalized.attributes.push(Attribute {
                            key: "COLOUR".to_string(),
                            value: AttributeValue::String(colour.to_string()),
                        });
                    }
                    continue;
                }
                let value = if !opencpn && (raw == 0 || raw == 1) {
                    AttributeValue::Boolean(raw == 1)
                } else {
                    AttributeValue::Integer(raw as i64)
                };
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value,
                });
            }
            'I' => {
                ensure_bytes!(2, "16-bit integer value");
                let raw = u16::from_le_bytes([cursor.rest()[0], cursor.rest()[1]]);
                cursor.advance(2);
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::Integer(raw as i16 as i64),
                });
            }
            'G' => {
                ensure_bytes!(4, "32-bit integer value");
                let r = cursor.rest();
                let raw = u32::from_le_bytes([r[0], r[1], r[2], r[3]]);
                cursor.advance(4);
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::Integer(raw as i32 as i64),
                });
            }
            'W' => {
                ensure_bytes!(2, "scaled value");
                let raw = u16::from_le_bytes([cursor.rest()[0], cursor.rest()[1]]);
                cursor.advance(2);
                let scaled = if opencpn {
                    raw as f64
                } else {
                    raw as i16 as f64
                };
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::Real(scaled / 10.0),
                });
            }
            'R' => {
                ensure_bytes!(4, "floating-point value");
                let r = cursor.rest();
                let bits = u32::from_le_bytes([r[0], r[1], r[2], r[3]]);
                cursor.advance(4);
                let float_value = f32::from_bits(bits);
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::Real(float_value as f64),
                });
            }
            'S' => {
                if !cursor.ensure(1) {
                    warn(
                        warnings,
                        feature_index,
                        format!(
                            "Attribute {} truncated before string payload; aborting attribute decoding",
                            attribute_id as i32
                        ),
                    );
                    return;
                }
                let Some(value) =
                    read_c_string(&mut cursor, feature_index, warnings, "String attribute")
                else {
                    return;
                };
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::String(value),
                });
            }
            'C' => {
                ensure_bytes!(3, "control prefix");
                cursor.advance(3);
                if !cursor.ensure(1) {
                    warn(
                        warnings,
                        feature_index,
                        format!(
                            "Attribute {} truncated before controlled string payload; aborting attribute decoding",
                            attribute_id as i32
                        ),
                    );
                    return;
                }
                let Some(value) = read_c_string(
                    &mut cursor,
                    feature_index,
                    warnings,
                    "Controlled string attribute",
                ) else {
                    return;
                };
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::String(value),
                });
            }
            'L' => {
                ensure_bytes!(1, "list length");
                let count = cursor.rest()[0];
                cursor.advance(1);
                ensure_bytes!(count as usize, "list payload");
                let elements = &cursor.rest()[..count as usize];
                let joined = elements
                    .iter()
                    .map(|e| (*e as i32).to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                cursor.advance(count as usize);
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::String(joined),
                });
            }
            _ => {
                warn(
                    warnings,
                    feature_index,
                    format!(
                        "Attribute {} uses unsupported type '{}'; storing remaining payload as binary and stopping",
                        attribute_id as i32, type_code
                    ),
                );
                let remaining = cursor.rest().to_vec();
                normalized.attributes.push(Attribute {
                    key: attribute_key,
                    value: AttributeValue::Binary(remaining),
                });
                return;
            }
        }
    }

    if cursor.remaining() > 0 {
        let n = cursor.remaining();
        let plural = if n != 1 { "s" } else { "" };
        warn(
            warnings,
            feature_index,
            format!("Attribute payload has {n} unused byte{plural}"),
        );
    }
}
