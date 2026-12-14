//! Probe a single cell and print its load outcome in detail.
//!   cargo run -p cm93-decode --example probe -- <cell-file>

use cm93_decode::{CellLoad, load_cell};

fn main() {
    let path = std::env::args().nth(1).expect("usage: probe <cell-file>");
    match load_cell(std::path::Path::new(&path)) {
        Ok(CellLoad::Complete(cell)) => {
            println!("COMPLETE features={}", cell.features.len());
        }
        Ok(CellLoad::Truncated { cell, reason }) => {
            println!(
                "TRUNCATED features_kept={} reason={:?}",
                cell.features.len(),
                reason
            );
        }
        Err(e) => println!("ERROR {e}"),
    }
}
