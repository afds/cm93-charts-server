//! Integration test: the HTTP server's tiles against the batch pipeline.
//!
//! Requires real chart data (gated on `CM93_REAL_CHART_DIR`); skips cleanly
//! otherwise. The server cuts geometry at the tile edge and reads attributes
//! as OpenCPN does, so its bytes differ from the batch tiles (which match the
//! C++). For a single cell it must still draw the same features.

use std::collections::BTreeMap;
use std::io::Read;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_normalize::FeatureNormalizer;
use cm93_server::render::{RenderContext, render_tile_pbf};
use cm93_tile::{BinningOptions, Tile, TileOptions, tile_features};
use prost::Message;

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
) -> (RenderContext, Vec<cm93_normalize::NormalizedFeature>) {
    let mut dictionary = Dictionary::default();
    assert!(dictionary.load(dict_dir));

    let index = cm93_server::index::CellIndex::build(std::slice::from_ref(&cell.to_path_buf()));
    let ctx = RenderContext {
        index,
        dictionary,
        cell_cache: cm93_server::render::CellCache::new(16),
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
fn render_core_draws_what_the_batch_does_for_single_cell() {
    let Some((cell, dict_dir)) = first_cell_and_dict() else {
        eprintln!("[skip] CM93_REAL_CHART_DIR / dictionary not available");
        return;
    };
    let (min_zoom, max_zoom) = (9u32, 11u32);
    let (ctx, features) = build_ctx(&cell, &dict_dir);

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

    // Layer → feature count. Soundings are left out: the batch keeps only the
    // first one of each group.
    let counts = |tile: &Tile| -> BTreeMap<String, usize> {
        tile.layers
            .iter()
            .filter(|l| l.name != "soundings")
            .map(|l| (l.name.clone(), l.features.len()))
            .collect()
    };
    let (mut served_total, mut batch_total) = (0, 0);
    for rendered in &batch_tiles {
        let c = rendered.coordinate;
        let batch = counts(&rendered.tile);
        batch_total += batch.values().sum::<usize>();
        // The batch also emits tiles a feature's bounding box touches but the
        // feature itself does not.
        let Some(served) = render_tile_pbf(&ctx, c.z, c.x, c.y) else {
            continue;
        };
        for (layer, count) in counts(&Tile::decode(served.as_slice()).unwrap()) {
            // The margin around a tile adds a few features beyond its edge.
            served_total += count;
            assert!(
                batch.contains_key(&layer) || count < 10,
                "{layer} only in served {c:?}"
            );
        }
    }
    eprintln!("[ok] served {served_total} features, batch {batch_total}");
    assert!(served_total * 10 > batch_total * 8, "features went missing");
}

#[tokio::test]
async fn http_serves_tiles_and_probes() {
    let Some((cell, dict_dir)) = first_cell_and_dict() else {
        eprintln!("[skip] CM93_REAL_CHART_DIR / dictionary not available");
        return;
    };
    let (min_zoom, max_zoom) = (9u32, 10u32);
    let (ctx, features) = build_ctx(&cell, &dict_dir);

    let options = TileOptions {
        binning: BinningOptions {
            min_zoom,
            max_zoom,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };
    // Pick a populated tile from the batch output.
    let (batch_tiles, _w) = tile_features(&features, &options);
    let (target, expected) = batch_tiles
        .iter()
        .map(|t| t.coordinate)
        .find_map(|c| Some((c, render_tile_pbf(&ctx, c.z, c.x, c.y)?)))
        .expect("a populated tile");

    let state = Arc::new(cm93_server::app::AppState {
        ctx,
        base_url: "http://test".to_string(),
        min_zoom,
        max_zoom,
    });
    let app = cm93_server::app::build_router(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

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

    assert_eq!(gunzip(&body), expected);
}
