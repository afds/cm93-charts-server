//! ISO/IEC 8211 records, as S-100 Part 10a uses them.

const UNIT: u8 = 0x1f;
const FIELD: u8 = 0x1e;

/// The most bytes a record can have: its length is written in five digits.
pub const MAX_RECORD: usize = 99_999;

/// A record with more in it than its length can tell.
#[derive(Debug, PartialEq, Eq)]
pub struct RecordTooLong;

/// One field of a record: its tag and its subfields, already encoded.
pub struct Field {
    tag: &'static str,
    data: Vec<u8>,
}

impl Field {
    pub fn new(tag: &'static str) -> Self {
        Field {
            tag,
            data: Vec::new(),
        }
    }

    pub fn u8(mut self, value: u8) -> Self {
        self.data.push(value);
        self
    }

    pub fn u16(mut self, value: u16) -> Self {
        self.data.extend(value.to_le_bytes());
        self
    }

    pub fn u32(mut self, value: u32) -> Self {
        self.data.extend(value.to_le_bytes());
        self
    }

    pub fn i32(mut self, value: i32) -> Self {
        self.data.extend(value.to_le_bytes());
        self
    }

    pub fn f64(mut self, value: f64) -> Self {
        self.data.extend(value.to_le_bytes());
        self
    }

    /// Text of any length. Control characters would end it early; a line break
    /// is the only one kept.
    pub fn text(mut self, value: &str) -> Self {
        let kept = value.chars().filter(|c| *c == '\n' || !c.is_control());
        let mut buffer = [0; 4];
        for c in kept {
            self.data.extend(c.encode_utf8(&mut buffer).as_bytes());
        }
        self.data.push(UNIT);
        self
    }

    /// Text of a fixed length known to the reader, which has no terminator.
    pub fn fixed_text(mut self, value: &str) -> Self {
        self.data.extend(value.as_bytes());
        self
    }
}

/// What the file's first record says about a field.
pub struct Definition {
    pub tag: &'static str,
    /// Structure (1 vector, 2 array, 3 both) and type (1 binary, 6 mixed).
    pub kind: &'static str,
    pub name: &'static str,
    /// Subfield labels; `*` starts the repeated ones.
    pub labels: &'static str,
    pub formats: &'static str,
}

/// The data descriptive record: the definitions of every field in the file.
/// `parents` lists which field each one belongs to, as pairs of tags.
pub fn write_descriptive_record(
    out: &mut Vec<u8>,
    parents: &str,
    definitions: &[Definition],
) -> Result<(), RecordTooLong> {
    let mut fields = vec![("0000", {
        let mut data = Vec::from(format!("0000;&   \u{1f}{parents}"));
        data.push(FIELD);
        data
    })];
    for d in definitions {
        let mut data = Vec::from(d.kind);
        data.extend(b"00;&");
        data.extend(if d.kind.ends_with('6') {
            b"%/G"
        } else {
            b"   "
        });
        data.extend(format!("{}\u{1f}{}\u{1f}{}", d.name, d.labels, d.formats).bytes());
        data.push(FIELD);
        fields.push((d.tag, data));
    }
    write(out, "3LE1 09", " ! ", &fields)
}

/// A data record.
pub fn write_record(out: &mut Vec<u8>, fields: Vec<Field>) -> Result<(), RecordTooLong> {
    let fields: Vec<_> = fields
        .into_iter()
        .map(|f| {
            let mut data = f.data;
            data.push(FIELD);
            (f.tag, data)
        })
        .collect();
    write(out, " D     ", "   ", &fields)
}

fn write(
    out: &mut Vec<u8>,
    leader: &str,
    extension: &str,
    fields: &[(&str, Vec<u8>)],
) -> Result<(), RecordTooLong> {
    let digits = |n: usize| n.to_string().len();
    let length_digits = digits(fields.iter().map(|f| f.1.len()).max().unwrap_or(0));
    let area: usize = fields.iter().map(|f| f.1.len()).sum();
    let last = area - fields.last().map_or(0, |f| f.1.len());
    let position_digits = digits(last);
    let base = 24 + fields.len() * (4 + length_digits + position_digits) + 1;
    let total = base + area;
    if total > MAX_RECORD {
        return Err(RecordTooLong);
    }

    out.extend(
        format!("{total:05}{leader}{base:05}{extension}{length_digits}{position_digits}04").bytes(),
    );
    let mut position = 0;
    for (tag, data) in fields {
        out.extend(
            format!(
                "{tag}{:0length_digits$}{position:0position_digits$}",
                data.len()
            )
            .bytes(),
        );
        position += data.len();
    }
    out.push(FIELD);
    for (_, data) in fields {
        out.extend(data);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_describes_its_own_layout() {
        let mut out = Vec::new();
        write_record(
            &mut out,
            vec![
                Field::new("PRID").u8(110).u32(1).u16(1).u8(1),
                Field::new("C2IT").i32(-1).i32(2),
            ],
        )
        .unwrap();
        // As in the IHO's S-164 test datasets.
        assert_eq!(
            &out[..38],
            b"00055 D     00037   1104PRID90C2IT99\x1en".as_slice()
        );
        assert_eq!(out.len(), 55);
        assert_eq!(out[54], FIELD);
    }

    #[test]
    fn record_too_long_is_not_written() {
        let mut out = Vec::new();
        let field = Field::new("ATTR").text(&"a".repeat(MAX_RECORD));
        assert_eq!(write_record(&mut out, vec![field]), Err(RecordTooLong));
        assert!(out.is_empty());
    }

    #[test]
    fn text_cannot_end_a_field_early() {
        let field = Field::new("ATTR").text("a\u{1e}b\u{1f}\nc");
        assert_eq!(field.data, b"ab\nc\x1f");
    }
}
