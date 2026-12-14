//! Integration test: the HTTP server's tiles match the batch pipeline.
//!
//! Requires real chart data (gated on `CM93_REAL_CHART_DIR`); skips cleanly
//! otherwise. For a single cell, the server's merged tile equals the batch tile
//! (no overlap), and the batch tile is already verified byte-identical to the
//! C++ output — so this transitively checks the server against C++.

use std::io::Read;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_normalize::FeatureNormalizer;
use cm93_server::render::{RenderContext, render_tile_pbf};
use cm93_tile::{BinningOptions, TileOptions, tile_features};

fn first_cell_and_dict() -> Option<(PathBuf, PathBuf)> {
    let root = std::env::var("CM93_REAL_CHART_DIR").ok()?;
    let root = PathBuf::from(root);
    if !root.exists() {
        return None;
    }
    // Use the subtree that ships its own dictionary.
    let dict_dir = root.join("00300420");
    if !dict_dir.join("CM93OBJ.DIC").exists() {
        return None;
    }
    // Find a reasonably-sized cell.
    let mut stack = vec![dict_dir.clone()];
    let mut best: Option<(u64, PathBuf)> = None;
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| x.len() == 1)
                .unwrap_or(false)
            {
                let sz = e.metadata().map(|m| m.len()).unwrap_or(0);
                if best.as_ref().map(|(b, _)| sz > *b).unwrap_or(true) {
                    best = Some((sz, p));
                }
            }
        }
    }
    best.map(|(_, p)| (p, dict_dir))
}

fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut d = flate2::read::GzDecoder::new(data);
    let mut out = Vec::new();
    d.read_to_end(&mut out).unwrap();
    out
}

fn build_ctx(
    cell: &std::path::Path,
    dict_dir: &std::path::Path,
    min_zoom: u32,
    max_zoom: u32,
) -> (RenderContext, Vec<cm93_normalize::NormalizedFeature>) {
    let mut dictionary = Dictionary::default();
    assert!(dictionary.load(dict_dir));

    let index = cm93_server::index::CellIndex::build(std::slice::from_ref(&cell.to_path_buf()));
    let options = TileOptions {
        binning: BinningOptions {
            min_zoom,
            max_zoom,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };
    let ctx = RenderContext {
        index,
        dictionary,
        cell_cache: cm93_server::render::CellCache::new(16),
        options,
    };

    // Batch features for the same cell, for the expected tiles.
    let mut dict2 = Dictionary::default();
    dict2.load(dict_dir);
    let cell_data = match load_cell(cell).unwrap() {
        CellLoad::Complete(c) | CellLoad::Truncated { cell: c, .. } => c,
    };
    let features = FeatureNormalizer::new()
        .normalize(&cell_data, &dict2)
        .features;
    (ctx, features)
}

#[test]
fn render_core_matches_batch_for_single_cell() {
    let Some((cell, dict_dir)) = first_cell_and_dict() else {
        eprintln!("[skip] CM93_REAL_CHART_DIR / dictionary not available");
        return;
    };
    let (min_zoom, max_zoom) = (9u32, 11u32);
    let (ctx, features) = build_ctx(&cell, &dict_dir, min_zoom, max_zoom);

    let options = TileOptions {
        binning: BinningOptions {
            min_zoom,
            max_zoom,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };
    let (batch_tiles, _w) = tile_features(&features, &options);
    assert!(!batch_tiles.is_empty(), "expected some batch tiles");

    let mut compared = 0;
    for rendered in &batch_tiles {
        let c = rendered.coordinate;
        let served = render_tile_pbf(&ctx, c.z, c.x, c.y).expect("server renders a non-empty tile");
        assert_eq!(
            served,
            rendered.tile.to_bytes(),
            "tile {}/{}/{} differs",
            c.z,
            c.x,
            c.y
        );
        compared += 1;
    }
    eprintln!("[ok] {compared} server tiles match batch output for single cell");
    assert!(compared > 0);
}

#[tokio::test]
async fn http_serves_tiles_and_probes() {
    let Some((cell, dict_dir)) = first_cell_and_dict() else {
        eprintln!("[skip] CM93_REAL_CHART_DIR / dictionary not available");
        return;
    };
    let (min_zoom, max_zoom) = (9u32, 10u32);
    let (ctx, features) = build_ctx(&cell, &dict_dir, min_zoom, max_zoom);

    let state = Arc::new(cm93_server::app::AppState {
        ctx,
        tile_url_template: "http://test/tiles/{z}/{x}/{y}.pbf".to_string(),
        min_zoom,
        max_zoom,
    });
    let app = cm93_server::app::build_router(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    // Pick a populated tile from the batch output.
    let options = TileOptions {
        binning: BinningOptions {
            min_zoom,
            max_zoom,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };
    let (batch_tiles, _w) = tile_features(&features, &options);
    let target = batch_tiles[0].coordinate;

    let base = format!("http://{addr}");
    let body = tokio::task::spawn_blocking(move || {
        // healthz
        let h = reqwest::blocking::get(format!("{base}/healthz")).unwrap();
        assert_eq!(h.status(), 200);
        // readyz
        let r = reqwest::blocking::get(format!("{base}/readyz")).unwrap();
        assert_eq!(r.status(), 200);
        // tilejson
        let tj = reqwest::blocking::get(format!("{base}/tilejson.json")).unwrap();
        assert_eq!(tj.status(), 200);
        let tj_text = tj.text().unwrap();
        assert!(tj_text.contains("\"tilejson\""));
        assert!(tj_text.contains("/tiles/"));
        // a populated tile
        let url = format!("{base}/tiles/{}/{}/{}.pbf", target.z, target.x, target.y);
        let resp = reqwest::blocking::get(&url).unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers().get("content-encoding").unwrap(), "gzip");
        resp.bytes().unwrap().to_vec()
    })
    .await
    .unwrap();

    // The served tile must match the batch tile for that coordinate.
    let expected = batch_tiles
        .iter()
        .find(|t| t.coordinate == target)
        .unwrap()
        .tile
        .to_bytes();
    assert_eq!(
        gunzip(&body),
        expected,
        "served tile payload differs from batch"
    );
    eprintln!("[ok] HTTP server served a tile matching batch output");
}
