//! Router-level HTTP tests that need no chart data.
//!
//! They drive the axum `Router` directly via `tower::ServiceExt::oneshot`, with
//! an empty cell index (so tiles resolve to `204 No Content`). This is enough to
//! pin the cross-cutting HTTP behavior that broke in the field: CORS headers on
//! responses, and the tiles URL being derived from the request `Host` rather
//! than the (possibly `0.0.0.0`) bind address.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use cm93_charts_server::app::{AppState, build_router};
use cm93_charts_server::index::CellIndex;
use cm93_charts_server::render::{CellCache, RenderContext, render_tile_pbf};
use cm93_decode::Dictionary;
use cm93_tile::Tile;
use http_body_util::BodyExt;
use prost::Message;
use tower::ServiceExt; // for `oneshot`

/// An AppState with no cells — every tile renders empty (204). The fallback
/// template intentionally uses the `0.0.0.0` wildcard so a test can prove the
/// served URL does NOT leak it when a Host header is present.
fn empty_state() -> Arc<AppState> {
    let ctx = RenderContext {
        index: CellIndex::build(&[]),
        dictionary: Dictionary::default(),
        cell_cache: CellCache::new(1),
        detail: 0,
    };
    Arc::new(AppState {
        ctx,
        base_url: "http://0.0.0.0:8080".to_string(),
        min_zoom: 0,
        max_zoom: 16,
    })
}

fn get_with_host(path: &str, origin: &str, host: &str) -> Request<Body> {
    Request::builder()
        .uri(path)
        .header(header::ORIGIN, origin)
        .header(header::HOST, host)
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn cors_header_present_on_tile_response() {
    let app = build_router(empty_state());
    // A populated dataset would 200; with no cells this is 204 — either way the
    // CORS header must be present (the field bug was a missing allow-origin).
    let resp = app
        .oneshot(get_with_host(
            "/tiles/9/290/150.pbf",
            "http://localhost:3000",
            "localhost:8080",
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .map(|v| v.to_str().unwrap()),
        Some("*"),
        "tile response must carry access-control-allow-origin"
    );
}

#[tokio::test]
async fn cors_header_present_on_style_and_tilejson() {
    for path in ["/style.json", "/tilejson.json"] {
        let app = build_router(empty_state());
        let resp = app
            .oneshot(get_with_host(
                path,
                "http://localhost:3000",
                "localhost:8080",
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{path}");
        assert_eq!(
            resp.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .map(|v| v.to_str().unwrap()),
            Some("*"),
            "{path} must carry access-control-allow-origin"
        );
    }
}

#[tokio::test]
async fn style_tiles_url_uses_request_host_not_bind_wildcard() {
    let app = build_router(empty_state());
    let resp = app
        .oneshot(get_with_host(
            "/style.json",
            "http://localhost:3000",
            "localhost:8080",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tiles = json["sources"]["cm93"]["tiles"][0].as_str().unwrap();

    assert_eq!(tiles, "http://localhost:8080/tiles/{z}/{x}/{y}.pbf");
    assert!(
        !tiles.contains("0.0.0.0"),
        "served URL must not leak the bind wildcard"
    );
}

/// Build state over real charts (gated). Returns None if data is absent.
fn real_state() -> Option<Arc<AppState>> {
    let root = std::env::var("CM93_REAL_CHART_DIR").ok()?;
    let root = std::path::PathBuf::from(root);
    let dict_dir = root.join("00300420");
    if !dict_dir.join("CM93OBJ.DIC").exists() {
        return None;
    }
    let mut dictionary = Dictionary::default();
    if !dictionary.load(&dict_dir) {
        return None;
    }
    let cells = cm93_decode::discover_cells(&dict_dir);
    let ctx = RenderContext {
        index: CellIndex::build(&cells),
        dictionary,
        cell_cache: CellCache::new(64),
        detail: 0,
    };
    Some(Arc::new(AppState {
        ctx,
        base_url: "http://0.0.0.0:8080".to_string(),
        min_zoom: 0,
        max_zoom: 16,
    }))
}

/// The field bug: a *populated* tile (HTTP 200) came back without the CORS
/// header. The 204 path is covered above; this covers the 200 path on real
/// data so the two cannot diverge.
#[tokio::test]
async fn cors_header_present_on_populated_tile() {
    let Some(state) = real_state() else {
        eprintln!("[skip] CM93_REAL_CHART_DIR / dictionary not available");
        return;
    };
    let app = build_router(state);
    // 9/291/150 covers Tallinn Bay (lon 24.6, lat 59.5) — populated in the corpus.
    let resp = app
        .oneshot(get_with_host(
            "/tiles/9/291/150.pbf",
            "http://localhost:3000",
            "localhost:8080",
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "expected a populated 200 tile"
    );
    assert_eq!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .map(|v| v.to_str().unwrap()),
        Some("*"),
        "populated tile (200) must carry access-control-allow-origin"
    );
}

#[tokio::test]
async fn x_forwarded_proto_sets_https_scheme() {
    let app = build_router(empty_state());
    let req = Request::builder()
        .uri("/style.json")
        .header(header::HOST, "charts.example.com")
        .header("x-forwarded-proto", "https")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tiles = json["sources"]["cm93"]["tiles"][0].as_str().unwrap();
    assert_eq!(tiles, "https://charts.example.com/tiles/{z}/{x}/{y}.pbf");
}

#[tokio::test]
async fn tiles_outside_zoom_range_are_not_found() {
    // empty_state serves z0..=16.
    let app = build_router(empty_state());
    let resp = app
        .oneshot(get_with_host(
            "/tiles/17/0/0.pbf",
            "http://localhost:3000",
            "localhost:8080",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

async fn get_tilejson(state: Arc<AppState>) -> serde_json::Value {
    let resp = build_router(state)
        .oneshot(get_with_host(
            "/tilejson.json",
            "http://localhost:3000",
            "localhost:8080",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn tilejson_lists_vector_layers_from_the_dictionary() {
    let dir = std::env::temp_dir().join(format!("cm93-tilejson-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("CM93OBJ.DIC"),
        "DEPARE|1|A|1|Depth area|DRVAL1|OBJNAM|\nODDITY|2|P|1|Unmapped|OBJNAM\n\
         SOUNDG|3|S|7|Soundings|OBJNAM\nBOYLAT|4|P|8|Buoy|CATLAM|COLMAR\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("CM93ATTR.DIC"),
        "DRVAL1|1|aFLOAT\nOBJNAM|2|aSTRING\nCATLAM|3|aBYTE\nCOLMAR|4|aBYTE\n",
    )
    .unwrap();
    let mut state = Arc::into_inner(empty_state()).unwrap();
    assert!(state.ctx.dictionary.load(&dir));
    std::fs::remove_dir_all(&dir).unwrap();

    let json = get_tilejson(Arc::new(state)).await;

    assert_eq!(
        json["vector_layers"],
        serde_json::json!([
            { "id": "BOYLAT", "fields": { "CATLAM": "Number", "COLOUR": "String", "RCID": "Number", "LNAM": "String" } },
            { "id": "DEPARE", "fields": { "DRVAL1": "Number", "OBJL": "Number", "OBJNAM": "String" } },
            { "id": "ODDITY", "fields": { "OBJNAM": "String", "RCID": "Number", "LNAM": "String" } },
            { "id": "SOUNDG", "fields": { "DEPTH": "Number", "OBJNAM": "String" } },
        ])
    );
}

/// Every layer and attribute in a real tile must be declared in the TileJSON.
#[tokio::test]
async fn vector_layers_cover_real_tiles() {
    let Some(state) = real_state() else {
        eprintln!("[skip] CM93_REAL_CHART_DIR / dictionary not available");
        return;
    };
    let json = get_tilejson(state.clone()).await;
    let layers = json["vector_layers"].as_array().unwrap();

    let mut undeclared = std::collections::BTreeSet::new();
    let mut checked = 0;
    // Tallinn Bay and its parents, from coastal to harbour scale.
    for (z, x, y) in [
        (6, 36, 18),
        (9, 291, 150),
        (11, 1164, 601),
        (13, 4659, 2406),
    ] {
        let Some(pbf) = render_tile_pbf(&state.ctx, z, x, y) else {
            continue;
        };
        for layer in Tile::decode(pbf.as_slice()).unwrap().layers {
            checked += 1;
            match layers.iter().find(|l| l["id"] == layer.name.as_str()) {
                None => {
                    undeclared.insert(layer.name.clone());
                }
                Some(declared) => {
                    for key in &layer.keys {
                        if declared["fields"].get(key).is_none() {
                            undeclared.insert(format!("{}.{key}", layer.name));
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 0, "no populated tiles to check");
    assert!(
        undeclared.is_empty(),
        "not in vector_layers: {undeclared:?}"
    );
}

/// A style with text does not load at all unless its glyphs do.
#[tokio::test]
async fn style_glyphs_url_serves_the_label_font() {
    let request = |path: &str| get_with_host(path, "http://localhost:3000", "localhost:8080");
    let app = build_router(empty_state());
    let style = app.clone().oneshot(request("/style.json")).await.unwrap();
    let body = style.into_body().collect().await.unwrap().to_bytes();
    let style: serde_json::Value = serde_json::from_slice(&body).unwrap();

    let path = style["glyphs"]
        .as_str()
        .unwrap()
        .strip_prefix("http://localhost:8080")
        .unwrap()
        .replace("{fontstack}", "Noto%20Sans%20Regular");
    let glyphs = app
        .clone()
        .oneshot(request(&path.replace("{range}", "0-255")))
        .await
        .unwrap();
    assert_eq!(glyphs.status(), StatusCode::OK);
    let missing = app
        .oneshot(request(&path.replace("{range}", "65024-65279")))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

/// Tiles in Tallinn Bay where the preferred band has a cell but charts nothing;
/// they came back empty until coarser bands filled the gaps.
#[tokio::test]
async fn uncharted_part_of_a_fine_band_is_filled_from_coarser_ones() {
    let Some(state) = real_state() else {
        eprintln!("[skip] CM93_REAL_CHART_DIR / dictionary not available");
        return;
    };
    let pbf = render_tile_pbf(&state.ctx, 13, 4656, 2400).expect("tile is charted");
    let tile = Tile::decode(pbf.as_slice()).unwrap();
    assert!(tile.layers.iter().any(|l| l.name == "DEPARE"));
}
