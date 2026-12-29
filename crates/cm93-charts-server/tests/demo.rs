//! Draws tiles from the charts in `demo/`, which unlike real CM93 data can be in
//! the repository.

use std::path::Path;

use cm93_charts_server::index::CellIndex;
use cm93_charts_server::render::{CellCache, RenderContext, render_tile_pbf};
use cm93_decode::{Dictionary, discover_cells};
use cm93_tile::Tile;
use prost::Message;

/// Layer names of the tile holding Newport Harbor at `zoom`.
fn layers(zoom: u32) -> Vec<String> {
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
    let tile = Tile::decode(tile.as_slice()).unwrap();
    tile.layers.into_iter().map(|l| l.name).collect()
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
