//! CM93 v2 cell decoder.
//!
//! This crate is the Rust port of the C++ `cm93` decoder
//! (`src/cm93/decode.cpp`, `cell.cpp`, `dictionary.cpp`). It takes a raw CM93
//! cell file plus a [`Dictionary`] and produces a decoded [`Cell`] of features
//! and geometry records. It owns no tiling, normalization, or I/O policy beyond
//! reading the cell file itself.
//!
//! The three pieces:
//! * [`xor`] — the per-byte de-obfuscation table.
//! * [`Dictionary`] — `CM93OBJ.DIC` / `CM93ATTR.DIC` class & attribute metadata.
//! * [`load_cell`] — header + record-table + feature-table parser, returning a
//!   [`CellLoad`] that distinguishes a complete parse from a non-fatal
//!   truncation of a corrupt cell.

pub mod cell;
pub mod dictionary;
pub mod discover;
pub mod types;
pub mod xor;

pub use cell::{CellError, CellLoad, TruncationReason, load_bounds, load_cell, parse_cell};
pub use dictionary::Dictionary;
pub use discover::{discover_cells, discover_dictionary, is_cell_file};
pub use types::{
    BoundingBox, Cell, Feature, FeatureGeometryRef, Header, Point2D, Point3D, Point3DRecord,
    VectorRecord,
};
