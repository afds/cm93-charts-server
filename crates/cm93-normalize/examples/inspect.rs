//! Rust port of the C++ `cm93-tiler inspect --format json` aggregation, for
//! parity testing. Walks a CM93 dataset, decodes + normalizes every cell, and
//! prints per-class geometry-kind counts as JSON sorted by frequency.
//!
//!   cargo run -p cm93-normalize --example inspect -- <dir>
//!
//! The JSON shape matches `PrintInspectJson` in the C++ `main.cpp` closely
//! enough to diff the `classes` array; floating bounds formatting may differ,
//! so the parity harness compares the `classes` counts specifically.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_normalize::{FeatureNormalizer, GeometryType};

#[derive(Default, Clone)]
struct ClassStats {
    name: String,
    object_type: u8,
    feature_count: u64,
    point_count: u64,
    line_count: u64,
    polygon_count: u64,
    point3d_count: u64,
    empty_count: u64,
}

fn collect_cells(root: &Path) -> Vec<PathBuf> {
    let mut cells = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(path);
            } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let b = ext.as_bytes();
                if b.len() == 1 && b[0].is_ascii_uppercase() {
                    cells.push(path);
                }
            }
        }
    }
    cells
}

/// Find a dictionary directory: the source itself, or the nearest ancestor that
/// contains CM93OBJ.DIC. Mirrors how the C++ resolves the dictionary.
fn find_dictionary_dir(source: &Path) -> Option<Dictionary> {
    let mut dir = Some(source);
    while let Some(d) = dir {
        let mut dict = Dictionary::default();
        if dict.load(d) {
            return Some(dict);
        }
        dir = d.parent();
    }
    None
}

fn main() {
    let source = std::env::args().nth(1).expect("usage: inspect <dir>");
    let source = PathBuf::from(source);

    let dictionary = find_dictionary_dir(&source).unwrap_or_else(|| {
        eprintln!("warning: no CM93OBJ.DIC found; class names will be blank");
        Dictionary::default()
    });

    let normalizer = FeatureNormalizer::new();
    let cells = collect_cells(&source);

    let mut cells_loaded = 0u64;
    let mut cells_failed = 0u64;
    let mut feature_total = 0u64;
    let mut by_class: BTreeMap<u8, ClassStats> = BTreeMap::new();

    for path in &cells {
        let cell = match load_cell(path) {
            Ok(CellLoad::Complete(c)) | Ok(CellLoad::Truncated { cell: c, .. }) => c,
            Err(_) => {
                cells_failed += 1;
                continue;
            }
        };
        cells_loaded += 1;

        let result = normalizer.normalize(&cell, &dictionary);
        feature_total += result.features.len() as u64;
        for feature in &result.features {
            let stats = by_class.entry(feature.object_type).or_default();
            stats.object_type = feature.object_type;
            if stats.name.is_empty() {
                stats.name = if !feature.class_name.is_empty() {
                    feature.class_name.clone()
                } else {
                    format!("class_{}", feature.object_type as i32)
                };
            }
            stats.feature_count += 1;
            match feature.geometry_type() {
                GeometryType::Point => stats.point_count += 1,
                GeometryType::LineString => stats.line_count += 1,
                GeometryType::Polygon => stats.polygon_count += 1,
                GeometryType::Point3D => stats.point3d_count += 1,
                _ => stats.empty_count += 1,
            }
        }
    }

    let mut sorted: Vec<&ClassStats> = by_class.values().collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.feature_count));

    println!("{{");
    println!("  \"cells_loaded\": {cells_loaded},");
    println!("  \"cells_failed\": {cells_failed},");
    println!("  \"feature_total\": {feature_total},");
    println!("  \"classes\": [");
    for (i, s) in sorted.iter().enumerate() {
        let comma = if i + 1 < sorted.len() { "," } else { "" };
        println!(
            "    {{\"name\":\"{}\",\"object_type\":{},\"count\":{},\"points\":{},\"lines\":{},\"polygons\":{},\"points_3d\":{},\"empty\":{}}}{comma}",
            s.name,
            s.object_type as i32,
            s.feature_count,
            s.point_count,
            s.line_count,
            s.polygon_count,
            s.point3d_count,
            s.empty_count
        );
    }
    println!("  ]");
    println!("}}");
}
