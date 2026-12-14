//! Tile-byte parity harness. Renders one CM93 cell through the Rust pipeline
//! and compares each produced tile against the C++ loose-tile output.
//!
//!   cargo run -p cm93-tile --example tile_parity -- <cell> <dict-dir> <cpp-tile-dir> <minz> <maxz>
//!
//! For each (z,x,y) the Rust pipeline produces, it reads the matching
//! `<cpp-dir>/z/x/y.mvt`, decodes both protobufs, and compares them
//! structurally (layers, features, tags, geometry) ignoring key/value pool
//! ordering. Reports tile counts and the first few mismatches.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_normalize::FeatureNormalizer;
use cm93_tile::vector_tile::Tile;
use cm93_tile::{BinningOptions, TileOptions, tile_features};
use prost::Message;

/// Canonical, order-independent view of a tile for comparison.
#[derive(Debug, PartialEq, Eq)]
struct CanonTile {
    // layer name -> sorted list of canonical features
    layers: BTreeMap<String, Vec<CanonFeature>>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CanonFeature {
    id: u64,
    geom_type: i32,
    geometry: Vec<u32>,
    // resolved (key, value-bytes) pairs, sorted
    attrs: Vec<(String, String)>,
}

fn value_repr(v: &cm93_tile::vector_tile::tile::Value) -> String {
    if let Some(s) = &v.string_value {
        format!("s:{s}")
    } else if let Some(f) = v.float_value {
        format!("f:{}", f.to_bits())
    } else if let Some(d) = v.double_value {
        format!("d:{}", d.to_bits())
    } else if let Some(i) = v.int_value {
        format!("i:{i}")
    } else if let Some(u) = v.uint_value {
        format!("u:{u}")
    } else if let Some(si) = v.sint_value {
        format!("si:{si}")
    } else if let Some(b) = v.bool_value {
        format!("b:{b}")
    } else if let Some(by) = &v.bytes_value {
        format!("by:{by:?}")
    } else {
        "none".to_string()
    }
}

fn canonicalize(tile: &Tile) -> CanonTile {
    let mut layers = BTreeMap::new();
    for layer in &tile.layers {
        let mut features = Vec::new();
        for f in &layer.features {
            let mut attrs = Vec::new();
            let mut i = 0;
            while i + 1 < f.tags.len() {
                let k = layer
                    .keys
                    .get(f.tags[i] as usize)
                    .cloned()
                    .unwrap_or_default();
                let v = layer
                    .values
                    .get(f.tags[i + 1] as usize)
                    .map(value_repr)
                    .unwrap_or_default();
                attrs.push((k, v));
                i += 2;
            }
            attrs.sort();
            features.push(CanonFeature {
                id: f.id.unwrap_or(0),
                geom_type: f.r#type.unwrap_or(0),
                geometry: f.geometry.clone(),
                attrs,
            });
        }
        features.sort();
        layers.insert(layer.name.clone(), features);
    }
    CanonTile { layers }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cell_path = PathBuf::from(&args[1]);
    let dict_dir = PathBuf::from(&args[2]);
    let cpp_dir = PathBuf::from(&args[3]);
    let min_zoom: u32 = args[4].parse().unwrap();
    let max_zoom: u32 = args[5].parse().unwrap();

    let mut dict = Dictionary::default();
    assert!(
        dict.load(&dict_dir),
        "failed to load dictionary at {}",
        dict_dir.display()
    );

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
    let (tiles, _warnings) = tile_features(&normalized.features, &options);

    let (mut matched, mut byte_identical, mut struct_only, mut missing, mut mismatched) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut shown = 0;

    for rendered in &tiles {
        let c = rendered.coordinate;
        let cpp_path = cpp_dir.join(format!("{}/{}/{}.mvt", c.z, c.x, c.y));
        let Ok(cpp_bytes) = std::fs::read(&cpp_path) else {
            missing += 1;
            if shown < 10 {
                eprintln!("MISSING cpp tile {}/{}/{}", c.z, c.x, c.y);
                shown += 1;
            }
            continue;
        };
        matched += 1;

        let rust_bytes = rendered.tile.encode_to_vec();
        if rust_bytes == cpp_bytes {
            byte_identical += 1;
            continue;
        }

        let cpp_tile = Tile::decode(&cpp_bytes[..]).expect("decode cpp tile");
        if canonicalize(&cpp_tile) == canonicalize(&rendered.tile) {
            struct_only += 1;
        } else {
            mismatched += 1;
            if shown < 10 {
                let rc = canonicalize(&rendered.tile);
                let cc = canonicalize(&cpp_tile);
                eprintln!(
                    "MISMATCH {}/{}/{}: rust_layers={:?} cpp_layers={:?}",
                    c.z,
                    c.x,
                    c.y,
                    rc.layers.keys().collect::<Vec<_>>(),
                    cc.layers.keys().collect::<Vec<_>>()
                );
                for (name, rf) in &rc.layers {
                    let Some(cf) = cc.layers.get(name) else {
                        continue;
                    };
                    if rf == cf {
                        continue;
                    }
                    eprintln!(
                        "  layer {name}: rust {} feats, cpp {} feats",
                        rf.len(),
                        cf.len()
                    );
                    if rf.len() == cf.len() {
                        for (a, b) in rf.iter().zip(cf.iter()) {
                            if a != b {
                                eprintln!(
                                    "    feat id={} geom_eq={} attrs_eq={}",
                                    a.id,
                                    a.geometry == b.geometry,
                                    a.attrs == b.attrs
                                );
                                break;
                            }
                        }
                    }
                }
                shown += 1;
            }
        }
    }

    let total_cpp = walk_count(&cpp_dir);
    println!("Rust tiles: {}", tiles.len());
    println!("C++ tiles:  {total_cpp}");
    println!("matched (same coord): {matched}");
    println!("  byte-identical:     {byte_identical}");
    println!("  struct-equal only:  {struct_only}");
    println!("  MISMATCHED:         {mismatched}");
    println!("rust coords missing from cpp: {missing}");
    if mismatched == 0 && missing == 0 && tiles.len() as u64 == total_cpp {
        println!("RESULT: PARITY OK");
    } else {
        println!("RESULT: DIFFERENCES PRESENT");
    }
}

fn walk_count(dir: &Path) -> u64 {
    let mut n = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|x| x.to_str()) == Some("mvt") {
                n += 1;
            }
        }
    }
    n
}
