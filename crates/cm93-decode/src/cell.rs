//! CM93 cell loader.
//!
//! Port of `src/cm93/cell.cpp`. Reads a CM93 v2 cell file, de-obfuscates it via
//! the [`crate::xor`] table, and parses the header, vector/point record tables,
//! and the feature record table.
//!
//! Because the XOR step is a stateless per-byte table lookup, this port reads
//! the whole file and decodes it once up front, then walks it with a [`Cursor`].
//! That is byte-for-byte equivalent to the C++ `read_and_decode`-per-field loop
//! but keeps the control flow linear.
//!
//! ## Quirks preserved from the C++ (do not "fix")
//!
//! * **`desc_len` over-counts by 4.** Every feature descriptor declares 4 more
//!   bytes than appear in the stream. The attribute branch reads `desc_len - 5`
//!   payload bytes; the non-attribute branch absorbs a lone trailing 4-byte
//!   budget. Mirrors OpenCPN's `obj_desc_bytes -= 5` accounting.
//! * **Corrupt-feature-table truncation is non-fatal.** ~3 cells in cm93_2015
//!   (e.g. `02870471.F`) have a corrupt feature whose declared size or element
//!   count is impossible. Rather than abort the whole cell, parsing stops and
//!   the features decoded so far are returned as [`CellLoad::Truncated`].
//! * **Geometry/related index range checks are deferred** to the normalizer, so
//!   a single bad index does not abort the cell here.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::types::{
    BoundingBox, Cell, Feature, FeatureGeometryRef, Point2D, Point3D, Point3DRecord, VectorRecord,
};
use crate::xor;

const SEMIMAJOR_AXIS_METERS: f64 = 6_378_388.0;
const COORDINATE_DIVISOR: f64 = 65_535.0;
const TWO_PI: f64 = std::f64::consts::PI * 2.0;

/// Outcome of loading a cell. A cell is [`Complete`](CellLoad::Complete) when
/// the full feature table parsed, or [`Truncated`](CellLoad::Truncated) when a
/// corrupt feature forced an early, non-fatal stop.
#[derive(Debug, Clone, PartialEq)]
pub enum CellLoad {
    Complete(Cell),
    Truncated {
        cell: Cell,
        reason: TruncationReason,
    },
}

impl CellLoad {
    /// The decoded cell regardless of completeness.
    pub fn cell(&self) -> &Cell {
        match self {
            CellLoad::Complete(cell) => cell,
            CellLoad::Truncated { cell, .. } => cell,
        }
    }

    /// Consume and return the decoded cell regardless of completeness.
    pub fn into_cell(self) -> Cell {
        match self {
            CellLoad::Complete(cell) => cell,
            CellLoad::Truncated { cell, .. } => cell,
        }
    }
}

/// Why a feature table was truncated. The C++ collapses all of these into a
/// silent `return true`; surfacing them lets the operator log which cells were
/// truncated and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TruncationReason {
    /// A descriptor declared more bytes than exist in the whole file
    /// (`cell.cpp:380-383`).
    DescriptorExceedsFile {
        feature_index: usize,
        obj_desc_bytes: u16,
    },
    /// An area's vertex count exceeded its descriptor budget
    /// (`cell.cpp:407-415`).
    AreaElementCountExceedsBudget { feature_index: usize },
    /// A line's vertex count exceeded its descriptor budget
    /// (`cell.cpp:448-454`).
    LineElementCountExceedsBudget { feature_index: usize },
}

/// Failure to load a cell.
#[derive(Debug, thiserror::Error)]
pub enum CellError {
    #[error("failed to open CM93 cell '{path}': {source}")]
    Open {
        path: String,
        #[source]
        source: std::io::Error,
    },
    /// A structural problem in the cell: short read, prolog mismatch, descriptor
    /// underflow, or a budget invariant violated. Carries a human-readable
    /// message mirroring the C++ error strings.
    #[error("{0}")]
    Format(String),
}

type Result<T> = std::result::Result<T, CellError>;

/// A forward-only reader over a fully decoded cell buffer. All multi-byte reads
/// are little-endian, matching the on-disk CM93 layout.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Cursor { data, pos: 0 }
    }

    fn underflow(label: &str) -> CellError {
        CellError::Format(format!("Failed to read {label}"))
    }

    fn read_u8(&mut self, label: &str) -> Result<u8> {
        let end = self.pos + 1;
        if end > self.data.len() {
            return Err(Self::underflow(label));
        }
        let v = self.data[self.pos];
        self.pos = end;
        Ok(v)
    }

    fn read_u16(&mut self, label: &str) -> Result<u16> {
        let end = self.pos + 2;
        if end > self.data.len() {
            return Err(Self::underflow(label));
        }
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos = end;
        Ok(v)
    }

    fn read_i32(&mut self, label: &str) -> Result<i32> {
        let end = self.pos + 4;
        if end > self.data.len() {
            return Err(Self::underflow(label));
        }
        let v = i32::from_le_bytes(self.data[self.pos..end].try_into().unwrap());
        self.pos = end;
        Ok(v)
    }

    fn read_f64(&mut self, label: &str) -> Result<f64> {
        let end = self.pos + 8;
        if end > self.data.len() {
            return Err(Self::underflow(label));
        }
        let v = f64::from_le_bytes(self.data[self.pos..end].try_into().unwrap());
        self.pos = end;
        Ok(v)
    }

    /// Read `count` raw bytes for an attribute payload.
    fn read_bytes(&mut self, count: usize, label: &str) -> Result<Vec<u8>> {
        let end = self.pos + count;
        if end > self.data.len() {
            return Err(Self::underflow(label));
        }
        let v = self.data[self.pos..end].to_vec();
        self.pos = end;
        Ok(v)
    }
}

/// Decrement `remaining` by `needed`, erroring on underflow. Mirrors the C++
/// `ensure_remaining` helper.
fn ensure_remaining(
    remaining: &mut i32,
    needed: i32,
    feature_index: usize,
    context: &str,
) -> Result<()> {
    if needed < 0 {
        return Err(CellError::Format("Invalid byte request".to_string()));
    }
    if *remaining < needed {
        return Err(CellError::Format(format!(
            "Descriptor byte underflow for feature {feature_index} while reading {context}"
        )));
    }
    *remaining -= needed;
    Ok(())
}

/// Load and decode a CM93 cell from `path`.
pub fn load_cell(path: &Path) -> Result<CellLoad> {
    let bytes = fs::read(path).map_err(|source| CellError::Open {
        path: path.display().to_string(),
        source,
    })?;
    let mut decoded = bytes;
    xor::decode_buffer(&mut decoded);
    parse_cell(&decoded)
}

/// Read only a cell's geographic bounds `[lon_min, lat_min, lon_max, lat_max]`
/// from its header, without decoding the records. Applies the same prolog
/// check as [`parse_cell`]; record-level corruption is only found by
/// [`load_cell`].
pub fn load_bounds(path: &Path) -> Result<[f64; 4]> {
    let open_err = |source| CellError::Open {
        path: path.display().to_string(),
        source,
    };
    let file = fs::File::open(path).map_err(open_err)?;
    let file_size = file.metadata().map_err(open_err)?.len();
    // Prolog (10 bytes) + the four bound doubles; a shorter file underflows below.
    let mut head = Vec::with_capacity(42);
    file.take(42).read_to_end(&mut head).map_err(open_err)?;
    xor::decode_buffer(&mut head);

    let mut cur = Cursor::new(&head);
    check_prolog(&mut cur, file_size)?;
    Ok([
        cur.read_f64("header lon_min")?,
        cur.read_f64("header lat_min")?,
        cur.read_f64("header lon_max")?,
        cur.read_f64("header lat_max")?,
    ])
}

/// Prolog: word0 (u16) + table1 (i32) + table2 (i32) must equal the file size.
/// This is the cheap corruption gate the C++ applies first.
fn check_prolog(cur: &mut Cursor, file_size: u64) -> Result<()> {
    let prolog_word0 = cur.read_u16("prolog word0")?;
    let prolog_table1 = cur.read_i32("prolog table1 length")?;
    let prolog_table2 = cur.read_i32("prolog table2 length")?;
    let header_sum = prolog_word0 as i64 + prolog_table1 as i64 + prolog_table2 as i64;
    if header_sum != file_size as i64 {
        return Err(CellError::Format(format!(
            "Prolog length mismatch: header sum {header_sum} does not match file size {file_size}"
        )));
    }
    Ok(())
}

/// Parse an already-decoded cell buffer. Exposed for tests that build synthetic
/// cells directly. `file_size` is the buffer length, used for the prolog check.
pub fn parse_cell(decoded: &[u8]) -> Result<CellLoad> {
    let file_size = decoded.len() as u64;
    let mut cur = Cursor::new(decoded);

    check_prolog(&mut cur, file_size)?;

    let mut cell = Cell::default();

    // --- Header (fixed layout, see cm93::Header).
    let h = &mut cell.header;
    h.lon_min = cur.read_f64("header lon_min")?;
    h.lat_min = cur.read_f64("header lat_min")?;
    h.lon_max = cur.read_f64("header lon_max")?;
    h.lat_max = cur.read_f64("header lat_max")?;
    h.easting_min = cur.read_f64("header easting_min")?;
    h.northing_min = cur.read_f64("header northing_min")?;
    h.easting_max = cur.read_f64("header easting_max")?;
    h.northing_max = cur.read_f64("header northing_max")?;
    h.usn_vector_records = cur.read_u16("header usn_vector_records")?;
    h.n_vector_record_points = cur.read_i32("header n_vector_record_points")?;
    h.m_46 = cur.read_i32("header m_46")?;
    h.m_4a = cur.read_i32("header m_4a")?;
    h.usn_point3d_records = cur.read_u16("header usn_point3d_records")?;
    h.m_50 = cur.read_i32("header m_50")?;
    h.m_54 = cur.read_i32("header m_54")?;
    h.usn_point2d_records = cur.read_u16("header usn_point2d_records")?;
    h.m_5a = cur.read_u16("header m_5a")?;
    h.m_5c = cur.read_u16("header m_5c")?;
    h.usn_feature_records = cur.read_u16("header usn_feature_records")?;
    h.m_60 = cur.read_i32("header m_60")?;
    h.m_64 = cur.read_i32("header m_64")?;
    h.m_68 = cur.read_u16("header m_68")?;
    h.m_6a = cur.read_u16("header m_6a")?;
    h.m_6c = cur.read_u16("header m_6c")?;
    h.m_nrelated_object_pointers = cur.read_i32("header m_nrelated_object_pointers")?;
    h.m_72 = cur.read_i32("header m_72")?;
    h.m_76 = cur.read_u16("header m_76")?;
    h.m_78 = cur.read_i32("header m_78")?;
    h.m_7c = cur.read_i32("header m_7c")?;

    // Negative-count guards (cell.cpp:169-195).
    if h.n_vector_record_points < 0 {
        return Err(CellError::Format(format!(
            "Header n_vector_record_points is negative: {}",
            h.n_vector_record_points
        )));
    }
    if h.m_50 < 0 {
        return Err(CellError::Format(format!(
            "Header m_50 is negative: {}",
            h.m_50
        )));
    }
    if h.m_nrelated_object_pointers < 0 {
        return Err(CellError::Format(format!(
            "Header m_nrelated_object_pointers is negative: {}",
            h.m_nrelated_object_pointers
        )));
    }
    if h.m_78 < 0 {
        return Err(CellError::Format(format!(
            "Header m_78 is negative: {}",
            h.m_78
        )));
    }

    // --- Coordinate transform. delta_x wraps if the cell crosses the antimeridian.
    let mut delta_x = h.easting_max - h.easting_min;
    if delta_x < 0.0 {
        delta_x += SEMIMAJOR_AXIS_METERS * TWO_PI;
    }
    let delta_y = h.northing_max - h.northing_min;

    cell.transform_x_rate = delta_x / COORDINATE_DIVISOR;
    cell.transform_y_rate = delta_y / COORDINATE_DIVISOR;
    cell.transform_x_origin = h.easting_min;
    cell.transform_y_origin = h.northing_min;
    cell.min_lat = h.lat_min;
    cell.min_lon = h.lon_min;

    let n_vector_record_points = h.n_vector_record_points;
    let m_78 = h.m_78;
    let usn_vector_records = h.usn_vector_records;
    let usn_point3d_records = h.usn_point3d_records;
    let usn_point2d_records = h.usn_point2d_records;
    let usn_feature_records = h.usn_feature_records;

    // --- Vector (polyline) records.
    cell.vector_records.reserve(usn_vector_records as usize);
    let mut total_vector_points: i64 = 0;
    for record_index in 0..usn_vector_records as usize {
        let point_count = cur.read_u16("vector record point count")?;

        let new_total = total_vector_points + point_count as i64;
        if new_total > n_vector_record_points as i64 {
            return Err(CellError::Format(
                "Vector point total exceeds header.n_vector_record_points".to_string(),
            ));
        }
        total_vector_points = new_total;

        let mut record = VectorRecord {
            index: record_index as u16,
            points: Vec::with_capacity(point_count as usize),
            bounds: BoundingBox::default(),
        };

        if point_count == 0 {
            cell.vector_records.push(record);
            continue;
        }

        let mut bounds = BoundingBox {
            x_min: u16::MAX,
            y_min: u16::MAX,
            x_max: u16::MIN,
            y_max: u16::MIN,
        };
        for _ in 0..point_count {
            let x = cur.read_u16("vector record point x")?;
            let y = cur.read_u16("vector record point y")?;
            record.points.push(Point2D { x, y });
            bounds.x_min = bounds.x_min.min(x);
            bounds.y_min = bounds.y_min.min(y);
            bounds.x_max = bounds.x_max.max(x);
            bounds.y_max = bounds.y_max.max(y);
        }
        record.bounds = bounds;
        cell.vector_records.push(record);
    }

    // --- 3D point (sounding) records.
    cell.point3d_records.reserve(usn_point3d_records as usize);
    for _ in 0..usn_point3d_records as usize {
        let point_count = cur.read_u16("point3d record point count")?;
        let mut record = Point3DRecord {
            points: Vec::with_capacity(point_count as usize),
        };
        for _ in 0..point_count {
            let x = cur.read_u16("point3d record point x")?;
            let y = cur.read_u16("point3d record point y")?;
            let z = cur.read_u16("point3d record point z")?;
            record.points.push(Point3D { x, y, z });
        }
        cell.point3d_records.push(record);
    }

    // --- 2D point records (flat list).
    cell.point2d_records.reserve(usn_point2d_records as usize);
    for _ in 0..usn_point2d_records as usize {
        let x = cur.read_u16("point2d record x")?;
        let y = cur.read_u16("point2d record y")?;
        cell.point2d_records.push(Point2D { x, y });
    }

    // --- Feature record table. This is where the corner cases live.
    cell.features.reserve(usn_feature_records as usize);
    let mut attribute_bytes_consumed: usize = 0;

    for feature_index in 0..usn_feature_records as usize {
        let raw_object_type = cur.read_u8("feature object_type")?;
        let raw_geom_prim = cur.read_u8("feature geometry_flags")?;
        let obj_desc_bytes = cur.read_u16("feature descriptor length")?;

        // A single descriptor larger than the whole file means a corrupt
        // feature table. Keep what we have and stop (non-fatal).
        if obj_desc_bytes as u64 > file_size {
            return Ok(CellLoad::Truncated {
                cell,
                reason: TruncationReason::DescriptorExceedsFile {
                    feature_index,
                    obj_desc_bytes,
                },
            });
        }

        let mut feature = Feature {
            object_type: raw_object_type,
            geometry_flags: raw_geom_prim,
            ..Feature::default()
        };

        let mut remaining = obj_desc_bytes as i32;
        let geometry_type = raw_geom_prim & 0x0f;
        match geometry_type {
            4 => {
                // Area: u16 element_count, then element_count geometry indices.
                ensure_remaining(&mut remaining, 2, feature_index, "area element count")?;
                let element_count = cur.read_u16("feature area element count")?;
                if element_count as i32 * 2 > remaining {
                    return Ok(CellLoad::Truncated {
                        cell,
                        reason: TruncationReason::AreaElementCountExceedsBudget { feature_index },
                    });
                }
                remaining -= element_count as i32 * 2;
                feature.geometry_refs.reserve(element_count as usize);
                for _ in 0..element_count {
                    let raw_index = cur.read_u16("feature area geometry index")?;
                    feature.geometry_refs.push(FeatureGeometryRef {
                        record_index: raw_index & 0x1fff,
                        segment_usage: (raw_index >> 13) as u8,
                    });
                }
            }
            2 => {
                // Line: identical structure to area.
                ensure_remaining(&mut remaining, 2, feature_index, "line element count")?;
                let element_count = cur.read_u16("feature line element count")?;
                if element_count as i32 * 2 > remaining {
                    return Ok(CellLoad::Truncated {
                        cell,
                        reason: TruncationReason::LineElementCountExceedsBudget { feature_index },
                    });
                }
                remaining -= element_count as i32 * 2;
                feature.geometry_refs.reserve(element_count as usize);
                for _ in 0..element_count {
                    let raw_index = cur.read_u16("feature line geometry index")?;
                    feature.geometry_refs.push(FeatureGeometryRef {
                        record_index: raw_index & 0x1fff,
                        segment_usage: (raw_index >> 13) as u8,
                    });
                }
            }
            1 => {
                // 2D point.
                ensure_remaining(&mut remaining, 2, feature_index, "point index")?;
                feature.point2d_index = Some(cur.read_u16("feature point index")?);
            }
            8 => {
                // 3D point.
                ensure_remaining(&mut remaining, 2, feature_index, "point3d index")?;
                feature.point3d_index = Some(cur.read_u16("feature point3d index")?);
            }
            _ => {}
        }

        // Related objects (flag 0x10): u8 count, then count u16 indices.
        if raw_geom_prim & 0x10 != 0 {
            ensure_remaining(&mut remaining, 1, feature_index, "related count")?;
            let related_count = cur.read_u8("feature related count")?;
            ensure_remaining(
                &mut remaining,
                related_count as i32 * 2,
                feature_index,
                "related indices",
            )?;
            feature
                .related_object_indices
                .reserve(related_count as usize);
            for _ in 0..related_count {
                feature
                    .related_object_indices
                    .push(cur.read_u16("feature related index")?);
            }
        }

        // Extended related word (flag 0x20): one u16.
        if raw_geom_prim & 0x20 != 0 {
            ensure_remaining(&mut remaining, 2, feature_index, "extended related word")?;
            feature.extended_related_object_word =
                Some(cur.read_u16("feature extended related word")?);
        }

        // Attribute block (flag 0x80): u8 count + (remaining - 5) payload bytes.
        // The 4 phantom budget bytes never appear in the stream.
        if raw_geom_prim & 0x80 != 0 {
            if remaining < 5 {
                return Err(CellError::Format(format!(
                    "Descriptor byte underflow for feature {feature_index} while reading attribute block"
                )));
            }
            feature.attribute_count = cur.read_u8("feature attribute count")?;
            let attribute_bytes = (remaining - 5) as usize;
            if attribute_bytes > 0 {
                feature.attribute_data =
                    cur.read_bytes(attribute_bytes, "feature attribute data")?;
            }

            attribute_bytes_consumed += attribute_bytes;
            if attribute_bytes_consumed > m_78 as usize {
                return Err(CellError::Format(format!(
                    "Attribute byte budget exceeded: {attribute_bytes_consumed} > {m_78}"
                )));
            }
            remaining = 0;
        } else if remaining == 4 {
            // Non-attribute features still declare 4 phantom trailing bytes.
            remaining = 0;
        }

        if remaining != 0 {
            return Err(CellError::Format(format!(
                "Unexpected descriptor bytes remaining for feature {feature_index}"
            )));
        }

        cell.features.push(feature);
    }

    Ok(CellLoad::Complete(cell))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid cell with zero records and zero features, then
    /// verify the prolog gate and an empty parse succeed.
    #[test]
    fn parses_empty_cell() {
        let cell = build_empty_cell();
        let load = parse_cell(&cell).expect("empty cell parses");
        let cell = load.into_cell();
        assert_eq!(cell.features.len(), 0);
        assert_eq!(cell.vector_records.len(), 0);
    }

    #[test]
    fn load_bounds_matches_full_parse() {
        let mut body = zero_header_body();
        for (i, v) in [-1.5f64, 2.25, 3.0, 4.75].iter().enumerate() {
            body[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
        let mut cell = with_prolog(body);
        let h = parse_cell(&cell).unwrap().into_cell().header;
        let path = std::env::temp_dir().join(format!("cm93-bounds-{}.A", std::process::id()));
        crate::xor::encode_buffer(&mut cell);
        std::fs::write(&path, &cell).unwrap();
        let bounds = load_bounds(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            bounds.unwrap(),
            [h.lon_min, h.lat_min, h.lon_max, h.lat_max]
        );
        assert_eq!(h.lon_min, -1.5);
    }

    #[test]
    fn rejects_prolog_mismatch() {
        let mut cell = build_empty_cell();
        // Corrupt the file by appending a byte so the prolog sum no longer matches.
        cell.push(0);
        let err = parse_cell(&cell).unwrap_err();
        assert!(matches!(err, CellError::Format(msg) if msg.contains("Prolog length mismatch")));
    }

    #[test]
    fn truncates_on_descriptor_larger_than_file() {
        // One feature whose declared descriptor length exceeds the file size.
        let cell = build_cell_with_one_feature(0xFFFF, &[]);
        let load = parse_cell(&cell).expect("oversized descriptor truncates, not errors");
        match load {
            CellLoad::Truncated {
                cell,
                reason: TruncationReason::DescriptorExceedsFile { feature_index, .. },
            } => {
                assert_eq!(feature_index, 0);
                assert_eq!(cell.features.len(), 0);
            }
            other => panic!("expected DescriptorExceedsFile truncation, got {other:?}"),
        }
    }

    // --- Test cell builders. Header is 0x80 bytes after the 10-byte prolog;
    // we lay out exactly the fields parse_cell reads, all little-endian.

    /// Header field bytes (everything after the 3 prolog values), with all
    /// counts zero. Returns the 0x7A-byte header body.
    fn zero_header_body() -> Vec<u8> {
        let mut b = Vec::new();
        // 8 f64 geographic/projected bounds.
        for _ in 0..8 {
            b.extend_from_slice(&0.0f64.to_le_bytes());
        }
        // usn_vector_records u16
        b.extend_from_slice(&0u16.to_le_bytes());
        // n_vector_record_points i32, m_46 i32, m_4a i32
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        // usn_point3d_records u16
        b.extend_from_slice(&0u16.to_le_bytes());
        // m_50 i32, m_54 i32
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        // usn_point2d_records u16, m_5a u16, m_5c u16
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        // usn_feature_records u16
        b.extend_from_slice(&0u16.to_le_bytes());
        // m_60 i32, m_64 i32
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        // m_68 u16, m_6a u16, m_6c u16
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        // m_nrelated_object_pointers i32, m_72 i32
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        // m_76 u16
        b.extend_from_slice(&0u16.to_le_bytes());
        // m_78 i32, m_7c i32
        b.extend_from_slice(&0i32.to_le_bytes());
        b.extend_from_slice(&0i32.to_le_bytes());
        b
    }

    /// Prepend a correct prolog (word0 + table1 + table2 == total length) to a
    /// post-prolog body. The prolog itself is 10 bytes (u16 + i32 + i32).
    fn with_prolog(body: Vec<u8>) -> Vec<u8> {
        let total = 10 + body.len();
        let word0: u16 = 0;
        let table1: i32 = 0;
        let table2: i32 = total as i32 - word0 as i32 - table1;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&word0.to_le_bytes());
        out.extend_from_slice(&table1.to_le_bytes());
        out.extend_from_slice(&table2.to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    fn build_empty_cell() -> Vec<u8> {
        with_prolog(zero_header_body())
    }

    /// Build a cell whose header advertises a single feature, with the given
    /// descriptor length and (geometry-flagless) descriptor body bytes.
    fn build_cell_with_one_feature(obj_desc_bytes: u16, desc_body: &[u8]) -> Vec<u8> {
        let mut body = zero_header_body();
        // Patch usn_feature_records (offset within body): it sits right after
        // the m_5c u16. Rebuild instead of patching to keep this readable.
        body = patch_feature_count(body, 1);
        // Feature record: object_type u8, geom_prim u8, obj_desc_bytes u16, body.
        body.push(7); // object_type
        body.push(0); // geometry_flags: no geometry, no attrs
        body.extend_from_slice(&obj_desc_bytes.to_le_bytes());
        body.extend_from_slice(desc_body);
        with_prolog(body)
    }

    /// Overwrite the usn_feature_records u16 in a freshly built zero header.
    fn patch_feature_count(mut body: Vec<u8>, count: u16) -> Vec<u8> {
        // Offset of usn_feature_records within the header body:
        // 8*8 (f64) + 2 (usn_vec) + 4*3 (n_vec,m46,m4a) + 2 (usn_p3d)
        // + 4*2 (m50,m54) + 2*3 (usn_p2d,m5a,m5c) = 64+2+12+2+8+6 = 94.
        let offset = 94;
        body[offset..offset + 2].copy_from_slice(&count.to_le_bytes());
        body
    }
}
