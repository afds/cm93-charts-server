//! Loads cells from a real CM93 dataset to catch decoder/format mismatches that
//! synthetic fixtures cannot exercise. Mirrors the C++
//! `test/cell_loader_real_data_test.cpp`: skips (passes) when the chart
//! directory is unavailable so CI without local data still passes.
//!
//! Point it at a dataset with `CM93_REAL_CHART_DIR=/path cargo test`.

use std::path::{Path, PathBuf};

use cm93_decode::{CellLoad, load_cell};

/// Walk `root` recursively, collecting up to `max_cells` files whose extension
/// is a single uppercase scale-band letter `.A`..=`.Z`.
fn collect_sample_cells(root: &Path, max_cells: usize) -> Vec<PathBuf> {
    let mut cells = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cells.len() >= max_cells {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(path);
                continue;
            }
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let bytes = ext.as_bytes();
                if bytes.len() == 1 && bytes[0].is_ascii_uppercase() {
                    cells.push(path);
                    if cells.len() >= max_cells {
                        break;
                    }
                }
            }
        }
    }
    cells
}

#[test]
fn loads_real_cells_without_descriptor_errors() {
    let Ok(chart_root) = std::env::var("CM93_REAL_CHART_DIR") else {
        eprintln!("[skip] CM93_REAL_CHART_DIR not set");
        return;
    };
    let chart_root = PathBuf::from(chart_root);
    if !chart_root.exists() {
        eprintln!(
            "[skip] CM93_REAL_CHART_DIR does not exist: {}",
            chart_root.display()
        );
        return;
    }

    const SAMPLE_SIZE: usize = 50;
    let cells = collect_sample_cells(&chart_root, SAMPLE_SIZE);
    if cells.is_empty() {
        eprintln!(
            "[skip] no real CM93 cells found under {}",
            chart_root.display()
        );
        return;
    }

    let mut loaded = 0;
    let mut truncated = 0;
    for path in &cells {
        match load_cell(path) {
            Ok(CellLoad::Complete(cell)) => {
                assert!(
                    !cell.features.is_empty(),
                    "real cell '{}' parsed but contains no features",
                    path.display()
                );
                loaded += 1;
            }
            Ok(CellLoad::Truncated { cell, reason }) => {
                // Truncation is a tolerated, non-fatal outcome for corrupt cells.
                eprintln!(
                    "[note] truncated cell '{}' ({} features kept): {:?}",
                    path.display(),
                    cell.features.len(),
                    reason
                );
                truncated += 1;
            }
            Err(e) => panic!("failed to load real cell '{}': {e}", path.display()),
        }
    }

    eprintln!(
        "[ok] loaded {}/{} real CM93 cells ({} truncated) from {}",
        loaded,
        cells.len(),
        truncated,
        chart_root.display()
    );
    assert!(loaded > 0, "expected at least one fully-parsed real cell");
}
