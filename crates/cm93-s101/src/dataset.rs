//! An S-101 dataset and its encoding (S-101 Annex B, S-100 Part 10a).

use std::collections::HashMap;

use crate::iso8211::{Definition, Field, RecordTooLong, write_descriptive_record, write_record};

/// Degrees to the integers coordinates are stored as.
pub const COORDINATE_FACTOR: f64 = 1e7;
/// Metres to the integers depths are stored as.
pub const DEPTH_FACTOR: f64 = 10.0;

/// Record types, as references between records name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum RecordType {
    Feature = 100,
    Point = 110,
    MultiPoint = 115,
    Curve = 120,
    CompositeCurve = 125,
    Surface = 130,
    Information = 150,
}

/// Longitude and latitude, multiplied by [`COORDINATE_FACTOR`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub lon: i32,
    pub lat: i32,
}

/// A reference to a spatial record, by its number (from 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpatialRef {
    pub record: RecordType,
    pub id: u32,
    /// For curves: against the direction the curve is stored in.
    pub reversed: bool,
}

#[derive(Debug, Clone)]
pub struct Point {
    pub position: Position,
    /// Its position is only approximate.
    pub approximate: bool,
}

#[derive(Debug, Clone)]
pub struct Curve {
    /// The numbers of the points it starts and ends on, which are also its
    /// first and last coordinates.
    pub begin: u32,
    pub end: u32,
    pub coordinates: Vec<Position>,
    pub approximate: bool,
}

/// An attribute; a complex one has children and no value. An empty value says
/// that it is not known.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub code: &'static str,
    pub value: String,
    pub children: Vec<Attribute>,
}

impl Attribute {
    pub fn simple(code: &'static str, value: impl ToString) -> Self {
        Attribute {
            code,
            value: value.to_string(),
            children: Vec::new(),
        }
    }

    pub fn complex(code: &'static str, children: Vec<Attribute>) -> Self {
        Attribute {
            code,
            value: String::new(),
            children,
        }
    }
}

/// A link from a feature to another, which plays `role` in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Association {
    pub code: &'static str,
    pub role: &'static str,
    /// Index of the other feature in [`Dataset::features`].
    pub feature: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Feature {
    pub code: &'static str,
    pub attributes: Vec<Attribute>,
    pub geometry: Vec<SpatialRef>,
    /// Curves along the edge of the cell, which are not to be drawn.
    pub masked: Vec<u32>,
    pub associations: Vec<Association>,
}

#[derive(Debug, Clone, Default)]
pub struct Dataset {
    /// File name, with its extension.
    pub file_name: String,
    pub title: String,
    /// `YYYYMMDD`.
    pub date: String,
    /// Name and S-101 code of the datum depths refer to.
    pub datum: (&'static str, u8),
    pub points: Vec<Point>,
    pub multipoints: Vec<Vec<(Position, i32)>>,
    pub curves: Vec<Curve>,
    pub composites: Vec<Vec<SpatialRef>>,
    /// Rings, the outer one first.
    pub surfaces: Vec<Vec<SpatialRef>>,
    pub features: Vec<Feature>,
}

/// Numbers the codes used in a dataset in the order they first appear.
#[derive(Default)]
struct Codes {
    numbers: HashMap<&'static str, u16>,
    list: Vec<&'static str>,
}

impl Codes {
    fn number(&mut self, code: &'static str) -> u16 {
        *self.numbers.entry(code).or_insert_with(|| {
            self.list.push(code);
            self.list.len() as u16
        })
    }

    fn field(&self, tag: &'static str) -> Option<Field> {
        if self.list.is_empty() {
            return None;
        }
        let mut field = Field::new(tag);
        for (i, code) in self.list.iter().enumerate() {
            field = field.text(code).u16(i as u16 + 1);
        }
        Some(field)
    }
}

const INSERT: u8 = 1;

impl Dataset {
    /// The dataset as a file.
    pub fn encode(&self) -> Result<Vec<u8>, RecordTooLong> {
        let mut features = Codes::default();
        let mut attributes = Codes::default();
        let mut associations = Codes::default();
        let mut roles = Codes::default();
        let approximate =
            self.points.iter().any(|p| p.approximate) || self.curves.iter().any(|c| c.approximate);

        // The records after the first; that one lists the codes they use.
        let mut body = Vec::new();
        self.write_reference_system(&mut body)?;
        if approximate {
            let quality = Attribute::simple("qualityOfHorizontalMeasurement", 4);
            write_record(
                &mut body,
                vec![
                    Field::new("IRID")
                        .u8(RecordType::Information as u8)
                        .u32(1)
                        .u16(1)
                        .u16(1)
                        .u8(INSERT),
                    attribute_field(&[quality], &mut attributes),
                ],
            )?;
            roles.number("theQualityInformation");
        }
        self.write_geometry(&mut body)?;
        for (i, feature) in self.features.iter().enumerate() {
            let id = i as u32 + 1;
            let mut fields = vec![
                Field::new("FRID")
                    .u8(RecordType::Feature as u8)
                    .u32(id)
                    .u16(features.number(feature.code))
                    .u16(1)
                    .u8(INSERT),
                // No agency has a number for CM93; 65535 is for unknown ones.
                Field::new("FOID").u16(65_535).u32(id).u16(1),
            ];
            if !feature.attributes.is_empty() {
                fields.push(attribute_field(&feature.attributes, &mut attributes));
            }
            for a in &feature.associations {
                fields.push(
                    Field::new("FASC")
                        .u8(RecordType::Feature as u8)
                        .u32(a.feature as u32 + 1)
                        .u16(associations.number(a.code))
                        .u16(roles.number(a.role))
                        .u8(INSERT),
                );
            }
            if !feature.geometry.is_empty() {
                let mut field = Field::new("SPAS");
                for r in &feature.geometry {
                    let orientation = match r.record {
                        RecordType::Curve | RecordType::CompositeCurve => 1 + u8::from(r.reversed),
                        RecordType::Surface => 1,
                        _ => 255,
                    };
                    field = field
                        .u8(r.record as u8)
                        .u32(r.id)
                        .u8(orientation)
                        .u32(u32::MAX)
                        .u32(u32::MAX)
                        .u8(INSERT);
                }
                fields.push(field);
            }
            if !feature.masked.is_empty() {
                let mut field = Field::new("MASK");
                for &curve in &feature.masked {
                    // 1: truncated by the data coverage limit
                    field = field
                        .u8(RecordType::Curve as u8)
                        .u32(curve)
                        .u8(1)
                        .u8(INSERT);
                }
                fields.push(field);
            }
            write_record(&mut body, fields)?;
        }

        let mut out = Vec::with_capacity(body.len() + 8192);
        write_descriptive_record(&mut out, PARENTS, DEFINITIONS)?;
        let mut general = vec![
            Field::new("DSID")
                .u8(10)
                .u32(1)
                .text("S-100 Part 10a")
                .text("5.2")
                .text("INT.IHO.S-101.2.1.0")
                .text("2.1")
                .text("1")
                .text(&self.file_name)
                .text(&self.title)
                .fixed_text(&self.date)
                .text("EN")
                .text("")
                .text("1")
                .u8(14)
                .u8(18),
            Field::new("DSSI")
                .f64(0.0)
                .f64(0.0)
                .f64(0.0)
                .u32(COORDINATE_FACTOR as u32)
                .u32(COORDINATE_FACTOR as u32)
                .u32(DEPTH_FACTOR as u32)
                .u32(u32::from(approximate))
                .u32(self.points.len() as u32)
                .u32(self.multipoints.len() as u32)
                .u32(self.curves.len() as u32)
                .u32(self.composites.len() as u32)
                .u32(self.surfaces.len() as u32)
                .u32(self.features.len() as u32),
        ];
        general.extend(attributes.field("ATCS"));
        if approximate {
            general.push(Field::new("ITCS").text("SpatialQuality").u16(1));
        }
        general.extend(features.field("FTCS"));
        if approximate {
            general.push(Field::new("IACS").text("SpatialAssociation").u16(1));
        }
        general.extend(associations.field("FACS"));
        general.extend(roles.field("ARCS"));
        write_record(&mut out, general)?;
        out.extend(body);
        Ok(out)
    }

    fn write_reference_system(&self, out: &mut Vec<u8>) -> Result<(), RecordTooLong> {
        let (name, code) = self.datum;
        write_record(
            out,
            vec![
                Field::new("CSID").u8(15).u32(1).u8(2),
                Field::new("CRSH")
                    .u8(1)
                    .u8(1)
                    .u8(1)
                    .text("WGS84")
                    .text("4326")
                    .u8(2)
                    .text(""),
                Field::new("CRSH")
                    .u8(2)
                    .u8(5)
                    .u8(3)
                    .text(&format!("Depth - {name}"))
                    .text("")
                    .u8(255)
                    .text(""),
                Field::new("CSAX").u8(12).u8(4),
                Field::new("VDAT")
                    .text(name)
                    .text(&code.to_string())
                    .u8(2)
                    .text(""),
            ],
        )?;
        Ok(())
    }

    fn write_geometry(&self, out: &mut Vec<u8>) -> Result<(), RecordTooLong> {
        let identifier = |tag, record: RecordType, index: usize| {
            Field::new(tag)
                .u8(record as u8)
                .u32(index as u32 + 1)
                .u16(1)
                .u8(INSERT)
        };
        // The one information record, SpatialQuality "approximate".
        let quality = || {
            Field::new("INAS")
                .u8(RecordType::Information as u8)
                .u32(1)
                .u16(1)
                .u16(1)
                .u8(INSERT)
        };

        for (i, point) in self.points.iter().enumerate() {
            let mut fields = vec![identifier("PRID", RecordType::Point, i)];
            if point.approximate {
                fields.push(quality());
            }
            fields.push(
                Field::new("C2IT")
                    .i32(point.position.lat)
                    .i32(point.position.lon),
            );
            write_record(out, fields)?;
        }
        for (i, soundings) in self.multipoints.iter().enumerate() {
            let mut list = Field::new("C3IL").u8(2);
            for (position, depth) in soundings {
                list = list.i32(position.lat).i32(position.lon).i32(*depth);
            }
            write_record(
                out,
                vec![identifier("MRID", RecordType::MultiPoint, i), list],
            )?;
        }
        for (i, curve) in self.curves.iter().enumerate() {
            let mut fields = vec![identifier("CRID", RecordType::Curve, i)];
            if curve.approximate {
                fields.push(quality());
            }
            let end = |id, topology| {
                Field::new("PTAS")
                    .u8(RecordType::Point as u8)
                    .u32(id)
                    .u8(topology)
            };
            fields.push(if curve.begin == curve.end {
                end(curve.begin, 3)
            } else {
                end(curve.begin, 1)
                    .u8(RecordType::Point as u8)
                    .u32(curve.end)
                    .u8(2)
            });
            fields.push(Field::new("SEGH").u8(4));
            let mut list = Field::new("C2IL");
            for p in &curve.coordinates {
                list = list.i32(p.lat).i32(p.lon);
            }
            fields.push(list);
            write_record(out, fields)?;
        }
        for (i, curves) in self.composites.iter().enumerate() {
            let mut list = Field::new("CUCO");
            for c in curves {
                list = list
                    .u8(c.record as u8)
                    .u32(c.id)
                    .u8(1 + u8::from(c.reversed));
            }
            write_record(
                out,
                vec![identifier("CCID", RecordType::CompositeCurve, i), list],
            )?;
        }
        for (i, rings) in self.surfaces.iter().enumerate() {
            let mut list = Field::new("RIAS");
            for (j, r) in rings.iter().enumerate() {
                list = list
                    .u8(r.record as u8)
                    .u32(r.id)
                    .u8(1 + u8::from(r.reversed))
                    .u8(if j == 0 { 1 } else { 2 })
                    .u8(INSERT);
            }
            write_record(out, vec![identifier("SRID", RecordType::Surface, i), list])?;
        }
        Ok(())
    }
}

/// Attributes as a flat list: each names its place among those of the same code
/// and parent, and the row of its parent.
fn attribute_field(attributes: &[Attribute], codes: &mut Codes) -> Field {
    fn add(
        mut field: Field,
        attributes: &[Attribute],
        parent: u16,
        row: &mut u16,
        codes: &mut Codes,
    ) -> Field {
        for (i, a) in attributes.iter().enumerate() {
            let index = 1 + attributes[..i].iter().filter(|b| b.code == a.code).count();
            field = field
                .u16(codes.number(a.code))
                .u16(index as u16)
                .u16(parent)
                .u8(INSERT)
                .text(&a.value);
            *row += 1;
            let own = *row;
            field = add(field, &a.children, own, row, codes);
        }
        field
    }
    add(Field::new("ATTR"), attributes, 0, &mut 0, codes)
}

const PARENTS: &str = "DSIDDSSIDSIDATCSDSIDITCSDSIDFTCSDSIDIACSDSIDFACSDSIDARCS\
    CSIDCRSHCRSHCSAXCRSHVDATIRIDATTRPRIDINASPRIDC2ITMRIDC3ILCRIDINASCRIDPTASCRIDSEGH\
    SEGHC2ILCCIDCUCOSRIDRIASFRIDFOIDFRIDATTRFRIDFASCFRIDSPASFRIDMASK";

const fn define(
    tag: &'static str,
    kind: &'static str,
    name: &'static str,
    labels: &'static str,
    formats: &'static str,
) -> Definition {
    Definition {
        tag,
        kind,
        name,
        labels,
        formats,
    }
}

const RECORD_LABELS: &str = "RCNM!RCID!RVER!RUIN";
const RECORD_FORMATS: &str = "(b11,b14,b12,b11)";

#[rustfmt::skip]
const DEFINITIONS: &[Definition] = &[
    define("DSID", "36", "Data Set Identification",
        "RCNM!RCID!ENSP!ENED!PRSP!PRED!PROF!DSNM!DSTL!DSRD!DSLG!DSAB!DSED\\\\*DSTC",
        "(b11,b14,7A,A(8),3A,b11)"),
    define("DSSI", "16", "Data Set Structure Information",
        "DCOX!DCOY!DCOZ!CMFX!CMFY!CMFZ!NOIR!NOPN!NOMN!NOCN!NOXN!NOSN!NOFR", "(3b48,10b14)"),
    define("ATCS", "26", "Attribute Codes", "*ATCD!ANCD", "(A,b12)"),
    define("ITCS", "26", "Information Type Codes", "*ITCD!ITNC", "(A,b12)"),
    define("FTCS", "26", "Feature Type Codes", "*FTCD!FTNC", "(A,b12)"),
    define("IACS", "26", "Information Association Codes", "*IACD!IANC", "(A,b12)"),
    define("FACS", "26", "Feature Association Codes", "*FACD!FANC", "(A,b12)"),
    define("ARCS", "26", "Association Role Codes", "*ARCD!ARNC", "(A,b12)"),
    define("CSID", "11", "Coordinate Reference System Record Identifier",
        "RCNM!RCID!NCRC", "(b11,b14,b11)"),
    define("CRSH", "16", "Coordinate Reference System Header",
        "CRIX!CRST!CSTY!CRNM!CRSI!CRSS!SCRI", "(3b11,2A,b11,A)"),
    define("CSAX", "21", "Coordinate System Axes", "*AXTY!AXUM", "(2b11)"),
    define("VDAT", "16", "Vertical Datum", "DTNM!DTID!DTSR!SCRI", "(2A,b11,A)"),
    define("IRID", "11", "Information Type Record Identifier",
        "RCNM!RCID!NITC!RVER!RUIN", "(b11,b14,2b12,b11)"),
    define("ATTR", "26", "Attribute", "*NATC!ATIX!PAIX!ATIN!ATVL", "(3b12,b11,A)"),
    define("INAS", "36", "Information Association",
        "RRNM!RRID!NIAC!NARC!IUIN\\\\*NATC!ATIX!PAIX!ATIN!ATVL", "(b11,b14,2b12,b11,3b12,b11,A)"),
    define("PRID", "11", "Point Record Identifier", RECORD_LABELS, RECORD_FORMATS),
    define("C2IT", "11", "2-D Integer Coordinate Tuple", "YCOO!XCOO", "(2b24)"),
    define("MRID", "11", "Multi Point Record Identifier", RECORD_LABELS, RECORD_FORMATS),
    define("C3IL", "31", "3-D Integer Coordinate List", "VCID\\\\*YCOO!XCOO!ZCOO", "(b11,3b24)"),
    define("CRID", "11", "Curve Record Identifier", RECORD_LABELS, RECORD_FORMATS),
    define("PTAS", "21", "Point Association", "*RRNM!RRID!TOPI", "(b11,b14,b11)"),
    define("SEGH", "11", "Segment Header", "INTP", "(b11)"),
    define("C2IL", "21", "2-D Integer Coordinate List", "*YCOO!XCOO", "(2b24)"),
    define("CCID", "11", "Composite Curve Record Identifier", RECORD_LABELS, RECORD_FORMATS),
    define("CUCO", "21", "Curve Component", "*RRNM!RRID!ORNT", "(b11,b14,b11)"),
    define("SRID", "11", "Surface Record Identifier", RECORD_LABELS, RECORD_FORMATS),
    define("RIAS", "21", "Ring Association",
        "*RRNM!RRID!ORNT!USAG!RAUI", "(b11,b14,3b11)"),
    define("FRID", "11", "Feature Type Record Identifier",
        "RCNM!RCID!NFTC!RVER!RUIN", "(b11,b14,2b12,b11)"),
    define("FOID", "11", "Feature Object Identifier", "AGEN!FIDN!FIDS", "(b12,b14,b12)"),
    define("FASC", "36", "Feature Association",
        "RRNM!RRID!NFAC!NARC!FAUI\\\\*NATC!ATIX!PAIX!ATIN!ATVL", "(b11,b14,2b12,b11,3b12,b11,A)"),
    define("SPAS", "21", "Spatial Association",
        "*RRNM!RRID!ORNT!SMIN!SMAX!SAUI", "(b11,b14,b11,2b14,b11)"),
    define("MASK", "21", "Masked Spatial Type", "*RRNM!RRID!MIND!MUIN", "(b11,b14,2b11)"),
];
