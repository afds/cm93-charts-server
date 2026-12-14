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
use cm93_decode::Dictionary;
use cm93_server::app::{AppState, build_router};
use cm93_server::index::CellIndex;
use cm93_server::render::{CellCache, RenderContext};
use cm93_tile::TileOptions;
use http_body_util::BodyExt;
use tower::ServiceExt; // for `oneshot`

/// An AppState with no cells — every tile renders empty (204). The fallback
/// template intentionally uses the `0.0.0.0` wildcard so a test can prove the
/// served URL does NOT leak it when a Host header is present.
fn empty_state() -> Arc<AppState> {
    let ctx = RenderContext {
        index: CellIndex::build(&[]),
        dictionary: Dictionary::default(),
        cell_cache: CellCache::new(1),
        options: TileOptions::default(),
    };
    Arc::new(AppState {
        ctx,
        tile_url_template: "http://0.0.0.0:8080/tiles/{z}/{x}/{y}.pbf".to_string(),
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
    let cells = cm93_server::index::discover_cells(&dict_dir);
    let ctx = RenderContext {
        index: CellIndex::build(&cells),
        dictionary,
        cell_cache: CellCache::new(64),
        options: TileOptions::default(),
    };
    Some(Arc::new(AppState {
        ctx,
        tile_url_template: "http://0.0.0.0:8080/tiles/{z}/{x}/{y}.pbf".to_string(),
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
