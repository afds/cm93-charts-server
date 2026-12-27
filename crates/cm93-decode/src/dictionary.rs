//! CM93 object/attribute dictionary.
//!
//! Port of `src/cm93/dictionary.cpp` + `include/cm93/dictionary.h`. The CM93
//! dictionary files (`CM93OBJ.DIC`, `CM93ATTR.DIC` / `ATTRLUT.DIC`) are
//! pipe-delimited text mapping numeric class/attribute IDs to names, geometry
//! kinds, and attribute value types.
//!
//! Two layouts exist in the wild and both are tolerated: production files are
//! `NAME|ID|...` while older fixtures are `ID|NAME|...`. A row is interpreted by
//! whichever of its first two tokens parses as an integer (`dictionary.cpp:292`).

use std::fs;
use std::path::{Path, PathBuf};

/// Geometry kind codes, matching the C++ `kGeometry*` constants.
pub const GEOMETRY_AREA: i32 = 3;
pub const GEOMETRY_LINE: i32 = 2;
pub const GEOMETRY_POINT: i32 = 1;
/// Returned when a class has no decodable geometry token.
pub const GEOMETRY_UNKNOWN: i32 = -1;

/// CM93 object and attribute metadata, indexed by numeric ID.
///
/// Lookups that fall outside the populated range return the same defaults as
/// the C++: empty names, `GEOMETRY_UNKNOWN`, and attribute type `'?'`.
#[derive(Debug, Default, Clone)]
pub struct Dictionary {
    loaded: bool,
    directory: PathBuf,
    class_names: Vec<String>,
    geometry_types: Vec<i32>,
    class_attributes: Vec<Vec<String>>,
    attribute_names: Vec<String>,
    attribute_types: Vec<char>,
}

impl Dictionary {
    /// Load the dictionary from the CM93 files under `directory`.
    ///
    /// Returns `true` when `CM93OBJ.DIC` is found and parsed. The attribute
    /// dictionary is optional; `ATTRLUT.DIC` is preferred over the legacy
    /// `CM93ATTR.DIC` when both exist (matching `dictionary.cpp:179-183`).
    pub fn load(&mut self, directory: &Path) -> bool {
        self.reset();

        let Some(classes_file) = find_dictionary_file(directory, "CM93OBJ.DIC") else {
            return false;
        };
        if !self.parse_classes_file(&classes_file) {
            return false;
        }

        if let Some(attrs) = find_dictionary_file(directory, "ATTRLUT.DIC") {
            self.parse_attributes_file(&attrs);
        } else if let Some(legacy) = find_dictionary_file(directory, "CM93ATTR.DIC") {
            self.parse_attributes_file(&legacy);
        }

        self.directory = directory.to_path_buf();
        self.loaded = true;
        true
    }

    /// True once a dictionary has been populated successfully.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Directory that provided the dictionary data.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Class name for `index`, or `""` when out of range.
    pub fn class_name(&self, index: i32) -> &str {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.class_names.get(i))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Geometry kind for `index` (`GEOMETRY_AREA`/`LINE`/`POINT`), or
    /// `GEOMETRY_UNKNOWN`.
    pub fn geometry_type(&self, index: i32) -> i32 {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.geometry_types.get(i).copied())
            .unwrap_or(GEOMETRY_UNKNOWN)
    }

    /// Every named class with the attribute names its dictionary row lists.
    pub fn classes(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.class_names
            .iter()
            .zip(&self.class_attributes)
            .filter(|(name, _)| !name.is_empty())
            .map(|(name, attributes)| (name.as_str(), attributes.as_slice()))
    }

    /// Value-type code of the attribute called `name`, or `'?'` when undefined.
    pub fn attribute_type_by_name(&self, name: &str) -> char {
        self.attribute_names
            .iter()
            .position(|n| n == name)
            .map_or('?', |i| self.attribute_types[i])
    }

    /// Attribute name for `index`, or `""` when out of range.
    pub fn attribute_name(&self, index: i32) -> &str {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.attribute_names.get(i))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Attribute value-type code for `index`, or `'?'` when undefined.
    pub fn attribute_type(&self, index: i32) -> char {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.attribute_types.get(i).copied())
            .unwrap_or('?')
    }

    fn reset(&mut self) {
        *self = Dictionary::default();
    }

    fn ensure_class_capacity(&mut self, capacity: usize) {
        if self.class_names.len() < capacity {
            self.class_names.resize(capacity, String::new());
        }
        if self.geometry_types.len() < capacity {
            self.geometry_types.resize(capacity, GEOMETRY_UNKNOWN);
        }
        if self.class_attributes.len() < capacity {
            self.class_attributes.resize(capacity, Vec::new());
        }
    }

    fn ensure_attribute_capacity(&mut self, capacity: usize) {
        if self.attribute_names.len() < capacity {
            self.attribute_names.resize(capacity, String::new());
        }
        if self.attribute_types.len() < capacity {
            self.attribute_types.resize(capacity, '?');
        }
    }

    fn parse_classes_file(&mut self, file_path: &Path) -> bool {
        let Ok(contents) = fs::read_to_string(file_path) else {
            return false;
        };

        // CM93OBJ.DIC layout: NAME|ID|GEOM|FACTOR|DESC|attr1|attr2|...
        // Rows whose first token is numeric are read as the legacy ID|NAME|...
        for line in contents.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }

            let tokens = split_pipe(trimmed);
            if tokens.len() < 2 {
                continue;
            }

            let (index_value, class_name) = match resolve_index_and_name(&tokens) {
                Some(pair) => pair,
                None => continue,
            };
            if index_value < 0 {
                continue;
            }

            let index = index_value as usize;
            self.ensure_class_capacity(index + 1);

            if !class_name.is_empty() {
                self.class_names[index] = class_name;
            }

            // Attribute names follow NAME|ID|GEOM|FACTOR|DESC.
            self.class_attributes[index] = tokens
                .iter()
                .skip(5)
                .filter(|t| !t.is_empty())
                .cloned()
                .collect();

            // First decodable geometry token after the name/id pair wins.
            let mut geometry = GEOMETRY_UNKNOWN;
            for token in &tokens[2..] {
                geometry = decode_geometry_token(token);
                if geometry != GEOMETRY_UNKNOWN {
                    break;
                }
            }
            if geometry != GEOMETRY_UNKNOWN {
                self.geometry_types[index] = geometry;
            }
        }

        true
    }

    fn parse_attributes_file(&mut self, file_path: &Path) {
        let Ok(contents) = fs::read_to_string(file_path) else {
            return;
        };

        // CM93ATTR.DIC layout: NAME|ID|TYPE|... (or legacy ID|NAME|TYPE).
        for line in contents.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }

            let tokens = split_pipe(trimmed);
            if tokens.len() < 2 {
                continue;
            }

            let (index_value, attribute_name) = match resolve_index_and_name(&tokens) {
                Some(pair) => pair,
                None => continue,
            };
            if index_value < 0 {
                continue;
            }

            let index = index_value as usize;
            self.ensure_attribute_capacity(index + 1);

            if !attribute_name.is_empty() {
                self.attribute_names[index] = attribute_name;
            }

            let mut type_code = '?';
            for token in &tokens[2..] {
                type_code = decode_attribute_value_type(token);
                if type_code != '?' {
                    break;
                }
            }
            // C++ unconditionally writes the resolved type (defaulting '?').
            self.attribute_types[index] = type_code;
        }
    }
}

/// Determine the `(id, name)` of a dictionary row by checking which of the
/// first two tokens is an integer. Mirrors the C++ resolution in both parsers.
fn resolve_index_and_name(tokens: &[String]) -> Option<(i32, String)> {
    if let Some(first) = parse_index(&tokens[0]) {
        let name = tokens.get(1).cloned().unwrap_or_default();
        Some((first, name))
    } else {
        parse_index(&tokens[1]).map(|second| (second, tokens[0].clone()))
    }
}

/// Parse a trimmed token as an `i32`, requiring the entire token be consumed
/// (matching the C++ `from_chars` check `result.ptr == end`).
fn parse_index(token: &str) -> Option<i32> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    token.parse::<i32>().ok()
}

/// Split a line on `|`, trimming whitespace from each field. A trailing `|`
/// yields a final empty field, matching the C++ `split_pipe`.
fn split_pipe(line: &str) -> Vec<String> {
    line.split('|')
        .map(|part| part.trim().to_string())
        .collect()
}

/// Map a geometry token (`A`/`L`/`P`, case-insensitive) to its code.
fn decode_geometry_token(token: &str) -> i32 {
    let token = token.trim();
    match token.chars().next().map(|c| c.to_ascii_uppercase()) {
        Some('A') => GEOMETRY_AREA,
        Some('L') => GEOMETRY_LINE,
        Some('P') => GEOMETRY_POINT,
        _ => GEOMETRY_UNKNOWN,
    }
}

/// Map a CM93 attribute value-type name to its single-char code.
/// Mirrors the `kAttributeMapping` table in `dictionary.cpp:110-118`.
fn decode_attribute_value_type(token: &str) -> char {
    let upper = token.trim().to_ascii_uppercase();
    match upper.as_str() {
        "AFLOAT" => 'R',
        "ABYTE" => 'B',
        "ASTRING" => 'S',
        "ACMPLX" => 'C',
        "ALIST" => 'L',
        "AWORD10" => 'W',
        "ALONG" => 'G',
        _ => '?',
    }
}

/// Find a dictionary file in `directory` by case-insensitive filename match,
/// mirroring `find_dictionary_file` in the C++.
fn find_dictionary_file(directory: &Path, target: &str) -> Option<PathBuf> {
    let lowered_target = target.to_ascii_lowercase();
    let entries = fs::read_dir(directory).ok()?;
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name();
        if name.to_string_lossy().to_ascii_lowercase() == lowered_target {
            return Some(entry.path());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_dict(dir: &Path, name: &str, contents: &str) {
        let mut f = fs::File::create(dir.join(name)).unwrap();
        f.write_all(contents.as_bytes()).unwrap();
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cm93-dict-test-{tag}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_name_first_layout() {
        let dir = temp_dir("name-first");
        write_dict(
            &dir,
            "CM93OBJ.DIC",
            "DEPARE|42|A|1|Depth area\nCOALNE|7|L|1|Coastline\n",
        );
        write_dict(
            &dir,
            "CM93ATTR.DIC",
            "DRVAL1|3|AFLOAT|\nOBJNAM|5|ASTRING|\n",
        );

        let mut dict = Dictionary::default();
        assert!(dict.load(&dir));
        assert_eq!(dict.class_name(42), "DEPARE");
        assert_eq!(dict.geometry_type(42), GEOMETRY_AREA);
        assert_eq!(dict.class_name(7), "COALNE");
        assert_eq!(dict.geometry_type(7), GEOMETRY_LINE);
        assert_eq!(dict.attribute_name(3), "DRVAL1");
        assert_eq!(dict.attribute_type(3), 'R');
        assert_eq!(dict.attribute_type(5), 'S');
    }

    #[test]
    fn parses_id_first_layout() {
        let dir = temp_dir("id-first");
        write_dict(&dir, "CM93OBJ.DIC", "42|DEPARE|A|1|Depth area\n");
        let mut dict = Dictionary::default();
        assert!(dict.load(&dir));
        assert_eq!(dict.class_name(42), "DEPARE");
        assert_eq!(dict.geometry_type(42), GEOMETRY_AREA);
    }

    #[test]
    fn out_of_range_lookups_return_defaults() {
        let dir = temp_dir("defaults");
        write_dict(&dir, "CM93OBJ.DIC", "DEPARE|42|A|1|x\n");
        let mut dict = Dictionary::default();
        assert!(dict.load(&dir));
        assert_eq!(dict.class_name(9999), "");
        assert_eq!(dict.geometry_type(9999), GEOMETRY_UNKNOWN);
        assert_eq!(dict.geometry_type(-1), GEOMETRY_UNKNOWN);
        assert_eq!(dict.attribute_name(9999), "");
        assert_eq!(dict.attribute_type(9999), '?');
    }

    #[test]
    fn missing_classes_file_fails_load() {
        let dir = temp_dir("missing");
        let mut dict = Dictionary::default();
        assert!(!dict.load(&dir));
        assert!(!dict.is_loaded());
    }

    #[test]
    fn skips_comments_and_blank_lines() {
        let dir = temp_dir("comments");
        write_dict(
            &dir,
            "CM93OBJ.DIC",
            "; header comment\n\nDEPARE|42|A|1|x\n; trailing\n",
        );
        let mut dict = Dictionary::default();
        assert!(dict.load(&dir));
        assert_eq!(dict.class_name(42), "DEPARE");
    }
}
