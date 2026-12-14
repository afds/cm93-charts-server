//! Cell and dictionary discovery.
//!
//! Ports `DiscoverCells`, `IsCellFile`, and `DiscoverDictionary` from the C++
//! `main.cpp`, shared by the CLI and the server. Cell files are recognized by extension; the dictionary is the
//! directory containing `CM93OBJ.DIC`.

use std::path::{Path, PathBuf};

/// True if `path` looks like a CM93 cell file: a known whole-word extension, or
/// a single uppercase scale-band letter `.A`..=`.Z`.
pub fn is_cell_file(path: &Path) -> bool {
    let Some(ext_os) = path.extension() else {
        return false;
    };
    let raw = ext_os.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if matches!(lower.as_str(), "cm93" | "cm93d" | "cm93v" | "cm9" | "000") {
        return true;
    }
    // Single uppercase letter (the `.` is not part of `extension()`).
    let bytes = raw.as_bytes();
    bytes.len() == 1 && bytes[0].is_ascii_uppercase()
}

/// Recursively collect CM93 cell files under `source` (or just `source` itself
/// if it is a cell file), sorted for deterministic processing order.
pub fn discover_cells(source: &Path) -> Vec<PathBuf> {
    let mut cells = Vec::new();
    if source.is_file() {
        if is_cell_file(source) {
            cells.push(source.to_path_buf());
        }
        return cells;
    }
    if !source.is_dir() {
        return cells;
    }

    let mut stack = vec![source.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(ft) if ft.is_dir() => stack.push(path),
                Ok(ft) if ft.is_file() && is_cell_file(&path) => cells.push(path),
                _ => {}
            }
        }
    }

    cells.sort();
    cells
}

/// Find the directory containing `CM93OBJ.DIC` at or under `root` (if `root` is
/// a file, search its parent). Mirrors `DiscoverDictionary`.
pub fn discover_dictionary(root: &Path) -> Option<PathBuf> {
    if root.is_file() {
        return root.parent().and_then(discover_dictionary);
    }
    if !root.is_dir() {
        return None;
    }

    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(ft) if ft.is_dir() => stack.push(path),
                Ok(ft)
                    if ft.is_file()
                        && path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_ascii_lowercase() == "cm93obj.dic")
                            .unwrap_or(false) =>
                {
                    return path.parent().map(Path::to_path_buf);
                }
                _ => {}
            }
        }
    }
    None
}
