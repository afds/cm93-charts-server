//! Decoder smoke/parity scanner: walk a directory of CM93 cells, report how
//! many load completely, truncate, or fail. Compare the loaded/failed counts
//! against the C++ `cm93-tiler inspect --format json` over the same path.
//!
//!   cargo run -p cm93-decode --example scan -- <dir>

use std::path::{Path, PathBuf};

use cm93_decode::{CellLoad, load_cell};

fn collect(root: &Path) -> Vec<PathBuf> {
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

fn main() {
    let root = std::env::args().nth(1).expect("usage: scan <dir>");
    let cells = collect(Path::new(&root));
    let (mut complete, mut truncated, mut failed) = (0u64, 0u64, 0u64);
    for path in &cells {
        match load_cell(path) {
            Ok(CellLoad::Complete(_)) => complete += 1,
            Ok(CellLoad::Truncated { .. }) => truncated += 1,
            Err(e) => {
                failed += 1;
                eprintln!("FAIL {}: {e}", path.display());
            }
        }
    }
    println!(
        "discovered {} complete {} truncated {} failed {}",
        cells.len(),
        complete,
        truncated,
        failed
    );
}
