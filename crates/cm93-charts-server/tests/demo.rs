//! Draws tiles from the charts in `demo/`, which unlike real CM93 data can be in
//! the repository.

use std::path::Path;

use cm93_charts_server::index::CellIndex;
use cm93_charts_server::render::{CellCache, RenderContext, render_tile_pbf};
use cm93_decode::{Dictionary, discover_cells};
use cm93_tile::Tile;
use prost::Message;

/// The tile holding Newport Harbor at `zoom`.
fn harbour_tile(zoom: u32) -> Tile {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    let mut dictionary = Dictionary::default();
    assert!(dictionary.load(&demo));
    let ctx = RenderContext {
        index: CellIndex::build(&discover_cells(&demo)),
        dictionary,
        cell_cache: CellCache::new(4),
        detail: 0,
    };
    let (lon, lat) = (-71.327_f64, 41.485_f64.to_radians());
    let tiles = f64::from(1_u32 << zoom);
    let x = (lon + 180.0) / 360.0 * tiles;
    let y = (1.0 - lat.tan().asinh() / std::f64::consts::PI) / 2.0 * tiles;
    let tile = render_tile_pbf(&ctx, zoom, x as u32, y as u32).expect("a tile");
    Tile::decode(tile.as_slice()).unwrap()
}

fn layers(zoom: u32) -> Vec<String> {
    let layers = harbour_tile(zoom).layers.into_iter();
    layers.map(|l| l.name).collect()
}

#[test]
fn draws_the_demo_harbour_at_every_scale() {
    for zoom in [8, 12, 15] {
        let layers = layers(zoom);
        for expected in ["DEPARE", "LNDARE"] {
            assert!(
                layers.iter().any(|l| l == expected),
                "{expected} at z{zoom}"
            );
        }
    }
    let harbour = layers(14);
    for expected in ["SOUNDG", "BOYLAT", "LIGHTS", "SLCONS"] {
        assert!(
            harbour.iter().any(|l| l == expected),
            "{expected}: {harbour:?}"
        );
    }
}

/// Freeboard-SK opens its popup only for objects with an `RCID`, and tells them
/// apart by `LNAM`. It passes over any whose tile feature has a numeric id.
#[test]
fn objects_worth_tapping_carry_an_id() {
    let tile = harbour_tile(14);
    let mut seen = std::collections::HashSet::new();
    for layer in &tile.layers {
        let value = |tags: &[u32], key: &str| {
            let tag = tags.chunks(2).find(|t| layer.keys[t[0] as usize] == key)?;
            Some(layer.values[tag[1] as usize].clone())
        };
        let tappable = ["LIGHTS", "BOYLAT"].contains(&layer.name.as_str());
        for feature in &layer.features {
            assert_eq!(feature.id, None);
            let name = value(&feature.tags, "LNAM").and_then(|v| v.string_value);
            let record = value(&feature.tags, "RCID").and_then(|v| v.int_value);
            if tappable {
                assert!(record.is_some_and(|r| r > 0), "{}", layer.name);
                assert!(seen.insert(name.expect("LNAM")), "LNAM is unique");
            } else if layer.name == "SOUNDG" {
                assert_eq!((name, record), (None, None), "soundings stay small");
            }
        }
    }
    assert!(seen.len() > 5);
}
