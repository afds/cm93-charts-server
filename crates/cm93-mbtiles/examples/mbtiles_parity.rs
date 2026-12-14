//! MBTiles parity harness. Renders one CM93 cell to a Rust MBTiles file and
//! compares it against a C++-produced MBTiles: tile coordinates, gunzipped MVT
//! payloads (decoded + canonicalized), and metadata rows.
//!
//!   cargo run -p cm93-mbtiles --example mbtiles_parity -- \
//!       <cell> <dict-dir> <cpp.mbtiles> <minz> <maxz>

use std::io::Read;
use std::path::PathBuf;

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_mbtiles::{MbtilesOptions, MbtilesReader, MbtilesWriter};
use cm93_normalize::FeatureNormalizer;
use cm93_tile::{BinningOptions, TileOptions, tile_features};

fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut d = flate2::read::GzDecoder::new(data);
    let mut out = Vec::new();
    d.read_to_end(&mut out).expect("gunzip");
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cell_path = PathBuf::from(&args[1]);
    let dict_dir = PathBuf::from(&args[2]);
    let cpp_mbtiles = PathBuf::from(&args[3]);
    let min_zoom: u32 = args[4].parse().unwrap();
    let max_zoom: u32 = args[5].parse().unwrap();

    let mut dict = Dictionary::default();
    assert!(dict.load(&dict_dir), "load dictionary");

    let cell = match load_cell(&cell_path).expect("load cell") {
        CellLoad::Complete(c) | CellLoad::Truncated { cell: c, .. } => c,
    };
    let normalized = FeatureNormalizer::new().normalize(&cell, &dict);

    let options = TileOptions {
        binning: BinningOptions {
            min_zoom,
            max_zoom,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };
    let (tiles, _w) = tile_features(&normalized.features, &options);

    // Write a Rust MBTiles, matching the C++ generator_options string.
    let out_path = std::env::temp_dir().join("rust_parity.mbtiles");
    let _ = std::fs::remove_file(&out_path);
    let mut mopts = MbtilesOptions {
        output_path: out_path.clone(),
        ..MbtilesOptions::default()
    };
    mopts.generator_options = format!("zoom={min_zoom}-{max_zoom}");
    {
        let mut writer = MbtilesWriter::create(mopts).expect("create mbtiles");
        for rendered in &tiles {
            let layer_names: Vec<&str> = rendered
                .tile
                .layers
                .iter()
                .map(|l| l.name.as_str())
                .collect();
            writer.record_layers(layer_names);
            writer
                .put_tile(rendered.coordinate, &rendered.tile.to_bytes())
                .expect("put tile");
        }
        writer.finish().expect("finish");
    }

    let rust = MbtilesReader::open(&out_path).expect("open rust mbtiles");
    let cpp = MbtilesReader::open(&cpp_mbtiles).expect("open cpp mbtiles");

    // --- Tile parity: every Rust tile present in C++ with identical payload.
    let mut payload_identical = 0u64;
    let mut payload_diff = 0u64;
    let mut missing = 0u64;
    for rendered in &tiles {
        let rust_gz = rust
            .tile_gz(rendered.coordinate)
            .expect("rust tile")
            .expect("rust tile present");
        let Some(cpp_gz) = cpp.tile_gz(rendered.coordinate).expect("cpp tile") else {
            missing += 1;
            continue;
        };
        if gunzip(&rust_gz) == gunzip(&cpp_gz) {
            payload_identical += 1;
        } else {
            payload_diff += 1;
        }
    }

    let rust_count = rust.tile_count().expect("rust count");
    let cpp_count = cpp.tile_count().expect("cpp count");

    // --- Metadata parity (ignore description/name/generator which are config).
    let rust_meta = rust.metadata().expect("rust meta");
    let cpp_meta = cpp.metadata().expect("cpp meta");
    let mut meta_diff: Vec<String> = Vec::new();
    let keys = [
        "bounds",
        "center",
        "minzoom",
        "maxzoom",
        "format",
        "version",
        "type",
        "json",
        "generator_options",
    ];
    for k in keys {
        let r = rust_meta.get(k);
        let c = cpp_meta.get(k);
        if r != c {
            meta_diff.push(format!("  {k}: rust={r:?} cpp={c:?}"));
        }
    }

    println!("Rust tiles: {rust_count}  C++ tiles: {cpp_count}");
    println!("payload identical: {payload_identical}");
    println!("payload differing: {payload_diff}");
    println!("rust tiles missing from cpp: {missing}");
    if meta_diff.is_empty() {
        println!("metadata: ALL COMPARED KEYS MATCH");
    } else {
        println!("metadata MISMATCHES:");
        for d in &meta_diff {
            println!("{d}");
        }
    }

    if rust_count == cpp_count && payload_diff == 0 && missing == 0 && meta_diff.is_empty() {
        println!("RESULT: MBTILES PARITY OK");
    } else {
        println!("RESULT: DIFFERENCES PRESENT");
    }
}
