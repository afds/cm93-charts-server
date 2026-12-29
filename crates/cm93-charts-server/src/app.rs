//! axum HTTP application: routes, handlers, and shared state.
//!
//! Implements the primary endpoints from the design (§8.1): XYZ vector tiles,
//! TileJSON metadata, and liveness/readiness probes. CPU-bound rendering runs
//! on the blocking pool so the async executor stays responsive.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use cm93_decode::Dictionary;
use cm93_normalize::opencpn::{is_named_by_text, s57_class, s57_object_code};
use serde_json::{Value, json};
use tower_http::cors::{Any, CorsLayer};

use crate::render::{RenderContext, has_id, render_tile};
use crate::style::build_style;

/// Shared server state.
pub struct AppState {
    pub ctx: RenderContext,
    /// Fallback server URL used only when a request carries no usable `Host`
    /// header. Normal requests derive it from the request host so the
    /// advertised URLs always point back at whatever address the client
    /// actually reached (never the `0.0.0.0` bind wildcard).
    pub base_url: String,
    pub min_zoom: u32,
    pub max_zoom: u32,
}

/// This server's URL as the client sees it, from the request's `Host` header
/// (e.g. `http://localhost:8080`). Falls back to the configured one when no
/// host is present. Honors `X-Forwarded-Proto` so the scheme is correct behind
/// a TLS-terminating proxy.
fn base_url_for_request(headers: &HeaderMap, fallback: &str) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .filter(|h| !h.is_empty());
    match host {
        Some(host) => {
            let scheme = headers
                .get("x-forwarded-proto")
                .and_then(|h| h.to_str().ok())
                .filter(|s| !s.is_empty())
                .unwrap_or("http");
            format!("{scheme}://{host}")
        }
        None => fallback.to_string(),
    }
}

fn tiles_url(base_url: &str) -> String {
    format!("{base_url}/tiles/{{z}}/{{x}}/{{y}}.pbf")
}

/// Build the axum router with all routes wired to `state`.
///
/// A permissive CORS layer (any origin, GET) is attached so browser clients
/// like Freeboard-SK can fetch tiles cross-origin — the SignalK UI is served
/// from a different origin (port) than this tile server.
pub fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([axum::http::Method::GET])
        .allow_headers(Any);

    Router::new()
        // axum 0.8 disallows a literal suffix on a path-param segment, so the
        // last segment is captured whole (e.g. "12.pbf") and the extension is
        // stripped in the handler.
        .route("/tiles/{z}/{x}/{y_ext}", get(xyz_tile))
        .route("/tilejson.json", get(tilejson))
        .route("/style.json", get(style))
        .route("/fonts/{fontstack}/{range}", get(glyphs))
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .layer(cors)
        .with_state(state)
}

fn valid_tile_coords(z: u32, x: u32, y: u32) -> bool {
    if z > 24 {
        return false;
    }
    let max = 1u64 << z;
    (x as u64) < max && (y as u64) < max
}

/// `GET /tiles/{z}/{x}/{y}.pbf` — a gzipped MVT vector tile, 204 when empty.
async fn xyz_tile(
    Path((z, x, y_ext)): Path<(u32, u32, String)>,
    State(state): State<Arc<AppState>>,
) -> Response {
    // Accept either "12" or "12.pbf" for the last segment.
    let y_str = y_ext.strip_suffix(".pbf").unwrap_or(&y_ext);
    let Ok(y) = y_str.parse::<u32>() else {
        return (StatusCode::BAD_REQUEST, "invalid tile y").into_response();
    };
    if !valid_tile_coords(z, x, y) {
        return (StatusCode::BAD_REQUEST, "invalid tile coordinates").into_response();
    }
    // Outside the advertised range: clients overzoom from `maxzoom` instead.
    if z < state.min_zoom || z > state.max_zoom {
        return StatusCode::NOT_FOUND.into_response();
    }

    // Rendering is CPU-bound; keep it off the async executor.
    let result = tokio::task::spawn_blocking(move || render_tile(&state.ctx, z, x, y)).await;

    match result {
        Ok(Some(bytes)) => (
            [
                (header::CONTENT_TYPE, "application/x-protobuf"),
                (header::CONTENT_ENCODING, "gzip"),
                // Short TTL: tiles are cheap to re-fetch and the rendering is
                // evolving. A long max-age previously let browsers replay stale
                // responses (e.g. ones cached before CORS headers were added),
                // which surfaced as phantom CORS failures. `Vary: Origin` keeps
                // shared caches from serving one origin's response to another.
                (header::CACHE_CONTROL, "public, max-age=300"),
                (header::VARY, "Origin"),
            ],
            bytes,
        )
            .into_response(),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "render task failed").into_response(),
    }
}

/// `GET /tilejson.json` — TileJSON 3.0 metadata pointing at the XYZ endpoint.
async fn tilejson(headers: HeaderMap, State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let base_url = base_url_for_request(&headers, &state.base_url);
    Json(json!({
        "tilejson": "3.0.0",
        "name": "cm93",
        "scheme": "xyz",
        "tiles": [tiles_url(&base_url)],
        "minzoom": state.min_zoom,
        "maxzoom": state.max_zoom,
        "bounds": [-180.0, -85.05112877980659, 180.0, 85.05112877980659],
        "vector_layers": vector_layers(&state.ctx.dictionary),
    }))
}

/// TileJSON `vector_layers`: each layer the server can emit for this dictionary,
/// with its attributes. A layer is listed whether or not any cell uses it.
fn vector_layers(dictionary: &Dictionary) -> Vec<Value> {
    let mut layers: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    for (class_name, attributes) in dictionary.classes() {
        let class = s57_class(class_name);
        let fields = layers.entry(class).or_default();
        if class == "SOUNDG" {
            fields.insert("DEPTH", "Number");
        }
        if s57_object_code(class).is_some() {
            fields.insert("OBJL", "Number");
        }
        if has_id(class) {
            fields.insert("RCID", "Number");
            fields.insert("LNAM", "String");
        }
        for attribute in attributes {
            // Matches what `FeatureNormalizer::opencpn` decodes to.
            let (name, field_type) = match attribute.as_str() {
                "COLMAR" => ("COLOUR", "String"),
                "OBJNAM" if is_named_by_text(class) => continue,
                name @ ("QUASOU" | "CATLIT") => (name, "String"),
                name => (
                    name,
                    match dictionary.attribute_type_by_name(name) {
                        'B' | 'I' | 'G' | 'W' | 'R' => "Number",
                        'S' | 'C' | 'L' => "String",
                        _ => "Binary",
                    },
                ),
            };
            fields.insert(name, field_type);
        }
    }
    layers
        .into_iter()
        .map(|(id, fields)| json!({ "id": id, "fields": fields }))
        .collect()
}

/// `GET /style.json` — a minimal MapLibre style referencing this server's
/// tiles, so a client can load charts from a single URL.
async fn style(headers: HeaderMap, State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let base_url = base_url_for_request(&headers, &state.base_url);
    Json(build_style(
        &tiles_url(&base_url),
        &format!("{base_url}/fonts/{{fontstack}}/{{range}}.pbf"),
        state.min_zoom,
        state.max_zoom,
    ))
}

/// `GET /fonts/{fontstack}/{range}.pbf` — the label font. There is only one, so
/// the font name is ignored: a client's own style still gets readable text.
async fn glyphs(Path((_fontstack, range)): Path<(String, String)>) -> Response {
    let bytes: &'static [u8] = match range.as_str() {
        "0-255.pbf" => include_bytes!("../fonts/0-255.pbf"),
        "256-511.pbf" => include_bytes!("../fonts/256-511.pbf"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, "application/x-protobuf"),
            (header::CACHE_CONTROL, "public, max-age=604800"),
        ],
        bytes,
    )
        .into_response()
}

/// `GET /healthz` — liveness.
async fn healthz() -> impl IntoResponse {
    StatusCode::OK
}

/// `GET /readyz` — readiness; 503 until the cell index has cells.
async fn readyz(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    if state.ctx.index.is_empty() {
        (StatusCode::SERVICE_UNAVAILABLE, "cell index empty")
    } else {
        (StatusCode::OK, "ready")
    }
}
