//! A minimal S-52-inspired MapLibre GL style for the CM93 layer set.
//!
//! Served at `/style.json` so a browser client (Freeboard-SK, MapLibre) needs
//! only one URL. The style references this same server as its vector source, so
//! the `tiles` URL is filled in from the request-time base URL.
//!
//! Layers are named by S-57 class, as the tiles are. This style covers the main
//! ones for general MapLibre clients and QGIS; Freeboard-SK draws the same tiles
//! with its own S-52 symbols instead.

use serde_json::{Value, json};

/// The vector source id used throughout the style.
const SOURCE: &str = "cm93";
/// Open / deepest charted water: the lightest colour.
const DEEP_WATER: &str = "#e8f3fb";

/// The fill layers for the depth areas of `class`, shaded by the shallower edge
/// (DRVAL1, metres). An area without a depth counts as drying, as in OpenCPN:
/// CM93's intertidal areas have none. One layer per band because QGIS drops the
/// colours of a `step` expression. Shallower bands draw on top.
fn depth_layers(class: &str) -> Vec<Value> {
    let depth = json!(["coalesce", ["get", "DRVAL1"], -1]);
    // Name, colour, and the depths covered (from, below).
    let bands = [
        ("deep", DEEP_WATER, Some(10), None),
        ("medium", "#cfe6f6", Some(5), Some(10)),
        ("shallow", "#a9d0ec", Some(2), Some(5)),
        ("very-shallow", "#7fb4dd", Some(0), Some(2)),
        ("drying", "#9dbf9a", None, Some(0)),
    ];
    let layer = |(name, colour, from, below): (&str, &str, Option<i32>, Option<i32>)| {
        let mut filter = vec![json!("all")];
        filter.extend(from.map(|from| json!([">=", depth, from])));
        filter.extend(below.map(|below| json!(["<", depth, below])));
        json!({
            "id": format!("{class}-{name}"),
            "type": "fill",
            "source": SOURCE,
            "source-layer": class,
            "filter": filter,
            "paint": { "fill-color": colour, "fill-antialias": false }
        })
    };
    bands.into_iter().map(layer).collect()
}

/// Buoys or beacons of `class` as a dot in their (single) colour. Anything
/// striped or uncoloured is yellow.
fn mark_layer(class: &str, radius: f64) -> Value {
    json!({
        "id": class,
        "type": "circle",
        "source": SOURCE,
        "source-layer": class,
        "paint": {
            "circle-radius": radius,
            "circle-color": [
                "match", ["get", "COLOUR"],
                "1", "#ffffff",
                "2", "#000000",
                "3", "#c01010",  // red
                "4", "#1a7f1a",  // green
                "#d0b000"
            ],
            "circle-stroke-color": "#000000",
            "circle-stroke-width": 0.6
        }
    })
}

/// Build the full MapLibre style document.
///
/// `tiles_url` is the absolute `{z}/{x}/{y}` template clients should fetch
/// (e.g. `http://host:8080/tiles/{z}/{x}/{y}.pbf`), `glyphs_url` the one for the
/// label font; `min_zoom`/`max_zoom` bound the source.
pub fn build_style(tiles_url: &str, glyphs_url: &str, min_zoom: u32, max_zoom: u32) -> Value {
    let land = "#d8c89a"; // S-52 yellow-tan land
    let urban = "#c9b885"; // built-up areas, slightly darker than land
    let coastline = "#5a5042";
    let contour = "#8fb0cb";

    // Palette: S-52 "day bright" convention — deep/safe water is near-white,
    // shoaling water gets progressively DARKER blue so shallows stand out
    // (this is the opposite of an intuitive "deep = dark" ramp).
    let mut layers = vec![
        // Solid water backdrop so areas with no depth polygon still read as sea.
        json!({
            "id": "background-water",
            "type": "background",
            "paint": { "background-color": DEEP_WATER }
        }),
    ];
    let mut add = |more: Value| {
        if let Value::Array(more) = more {
            layers.extend(more);
        }
    };
    add(depth_layers("DEPARE").into());
    add(depth_layers("DRGARE").into());
    add(json!([
        // Land.
        {
            "id": "land-areas",
            "type": "fill",
            "source": SOURCE,
            "source-layer": "LNDARE",
            "paint": { "fill-color": land }
        },
        {
            "id": "built-up-areas",
            "type": "fill",
            "source": SOURCE,
            "source-layer": "BUAARE",
            "paint": { "fill-color": urban }
        },
        // Administrative / regulatory area limits are boundaries, not land —
        // draw them as thin outlines, never as a fill wash over the water.
        {
            "id": "harbour-areas",
            "type": "line",
            "source": SOURCE,
            "source-layer": "HRBARE",
            "paint": { "line-color": "#888066", "line-width": 0.6, "line-opacity": 0.6 }
        },
        {
            "id": "restricted-areas",
            "type": "line",
            "source": SOURCE,
            "source-layer": "RESARE",
            "paint": { "line-color": "#b03060", "line-width": 0.8, "line-dasharray": [2, 2], "line-opacity": 0.7 }
        },
        {
            "id": "caution-areas",
            "type": "line",
            "source": SOURCE,
            "source-layer": "CTNARE",
            "paint": { "line-color": "#b08000", "line-width": 0.8, "line-dasharray": [2, 2], "line-opacity": 0.7 }
        },
        {
            "id": "sea-areas",
            "type": "line",
            "source": SOURCE,
            "source-layer": "SEAARE",
            "paint": { "line-color": "#6a8fae", "line-width": 0.5, "line-opacity": 0.4 }
        },
        // Depth contours.
        {
            "id": "depth-contours",
            "type": "line",
            "source": SOURCE,
            "source-layer": "DEPCNT",
            "paint": { "line-color": contour, "line-width": 0.6, "line-opacity": 0.7 }
        },
        // Coastline on top of the fills.
        {
            "id": "coastlines",
            "type": "line",
            "source": SOURCE,
            "source-layer": "COALNE",
            "paint": { "line-color": coastline, "line-width": 1.2 }
        },
        // Navigation / recommended tracks.
        {
            "id": "navigation-lines",
            "type": "line",
            "source": SOURCE,
            "source-layer": "NAVLNE",
            "paint": { "line-color": "#b03060", "line-width": 0.8, "line-dasharray": [3, 2] }
        },
        {
            "id": "recommended-tracks",
            "type": "line",
            "source": SOURCE,
            "source-layer": "RECTRC",
            "paint": { "line-color": "#b03060", "line-width": 1.0 }
        },
        // Depths in metres. Where they collide the shallower one is kept.
        {
            "id": "soundings",
            "type": "symbol",
            "source": SOURCE,
            "source-layer": "SOUNDG",
            "layout": {
                // A token, not an expression: older clients know only these.
                "text-field": "{DEPTH}",
                "text-font": ["Noto Sans Regular"],
                "text-size": 11,
                "symbol-sort-key": ["get", "DEPTH"]
            },
            "paint": {
                "text-color": "#3a5a78",
                "text-halo-color": "#ffffff",
                "text-halo-width": 1
            }
        },
        // Dangers as small circles.
        {
            "id": "underwater-rocks",
            "type": "circle",
            "source": SOURCE,
            "source-layer": "UWTROC",
            "minzoom": 11,
            "paint": {
                "circle-radius": 2.0,
                "circle-color": "#1f3b56",
                "circle-stroke-color": "#ffffff",
                "circle-stroke-width": 0.5
            }
        },
        {
            "id": "obstructions",
            "type": "circle",
            "source": SOURCE,
            "source-layer": "OBSTRN",
            "paint": { "circle-radius": 2.5, "circle-color": "#7a1020" }
        },
        {
            "id": "wrecks",
            "type": "circle",
            "source": SOURCE,
            "source-layer": "WRECKS",
            "paint": {
                "circle-radius": 2.5,
                "circle-color": "#ffffff",
                "circle-stroke-color": "#7a1020",
                "circle-stroke-width": 1.5
            }
        }
    ]));
    // Aids to navigation.
    let marks = [
        ("BCNLAT", 2.5),
        ("BCNCAR", 2.5),
        ("BCNISD", 2.5),
        ("BCNSAW", 2.5),
        ("BCNSPP", 2.5),
        ("BOYLAT", 3.0),
        ("BOYCAR", 3.0),
        ("BOYISD", 3.0),
        ("BOYSAW", 3.0),
        ("BOYSPP", 3.0),
        ("BOYINB", 3.0),
    ];
    add(marks
        .map(|(class, radius)| mark_layer(class, radius))
        .to_vec()
        .into());
    add(json!([
        {
            "id": "lights",
            "type": "circle",
            "source": SOURCE,
            "source-layer": "LIGHTS",
            "paint": {
                "circle-radius": 3.5,
                "circle-color": "#ff00ff",
                "circle-opacity": 0.8,
                "circle-stroke-color": "#ffffff",
                "circle-stroke-width": 0.6
            }
        }
    ]));

    json!({
        "version": 8,
        "name": "CM93 minimal",
        "glyphs": glyphs_url,
        "sources": {
            SOURCE: {
                "type": "vector",
                "tiles": [tiles_url],
                "minzoom": min_zoom,
                "maxzoom": max_zoom,
            }
        },
        "layers": layers
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// QGIS drops the colours of a `step` expression, so each depth band must be
    /// its own layer with a literal colour. Shallower bands draw later (on top).
    #[test]
    fn depth_bands_are_separate_layers_with_literal_colours() {
        let style = build_style("t", "g", 0, 16);
        let bands: Vec<(&str, &str)> = style["layers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["source-layer"] == "DEPARE")
            .map(|l| {
                (
                    l["id"].as_str().unwrap(),
                    l["paint"]["fill-color"].as_str().expect("literal colour"),
                )
            })
            .collect();

        assert_eq!(
            bands,
            [
                ("DEPARE-deep", "#e8f3fb"),
                ("DEPARE-medium", "#cfe6f6"),
                ("DEPARE-shallow", "#a9d0ec"),
                ("DEPARE-very-shallow", "#7fb4dd"),
                ("DEPARE-drying", "#9dbf9a"),
            ]
        );
    }

    /// Intertidal areas carry no depth; they must never look like deep water.
    #[test]
    fn area_without_a_depth_is_drying() {
        let layers = depth_layers("DEPARE");
        let drying = layers.last().unwrap();
        assert_eq!(drying["id"], "DEPARE-drying");
        assert_eq!(
            drying["filter"],
            json!(["all", ["<", ["coalesce", ["get", "DRVAL1"], -1], 0]])
        );
    }
}
