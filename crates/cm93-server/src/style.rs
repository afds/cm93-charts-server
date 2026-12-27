//! A minimal S-52-inspired MapLibre GL style for the CM93 layer set.
//!
//! Served at `/style.json` so a browser client (Freeboard-SK, MapLibre) needs
//! only one URL. The style references this same server as its vector source, so
//! the `tiles` URL is filled in from the request-time base URL.
//!
//! Layer/attribute names match what `cm93-tile` actually emits (see the
//! `layer_map` table and a tile dump): `depth_areas` carries `DRVAL1`/`DRVAL2`
//! (metres) for depth shading; `land_areas`, `built_up_areas` etc. are
//! polygons; `coastlines`, `depth_contours` are lines; soundings/rocks/buoys/
//! lights are points.

use serde_json::{Value, json};

/// The vector source id used throughout the style.
const SOURCE: &str = "cm93";

/// A fill layer for the depth areas matching `filter`.
fn depth_band(name: &str, colour: &str, filter: Value) -> Value {
    json!({
        "id": format!("depth-areas-{name}"),
        "type": "fill",
        "source": SOURCE,
        "source-layer": "depth_areas",
        "filter": filter,
        "paint": { "fill-color": colour, "fill-antialias": false }
    })
}

/// Build the full MapLibre style document.
///
/// `tiles_url` is the absolute `{z}/{x}/{y}` template clients should fetch
/// (e.g. `http://host:8080/tiles/{z}/{x}/{y}.pbf`), `glyphs_url` the one for the
/// label font; `min_zoom`/`max_zoom` bound the source.
pub fn build_style(tiles_url: &str, glyphs_url: &str, min_zoom: u32, max_zoom: u32) -> Value {
    // Palette: S-52 "day bright" convention — deep/safe water is near-white,
    // shoaling water gets progressively DARKER blue so shallows stand out
    // (this is the opposite of an intuitive "deep = dark" ramp).
    let deep_water = "#e8f3fb"; // open / deepest charted water — lightest
    let medium_water = "#cfe6f6";
    let shallow_water = "#a9d0ec";
    let very_shallow = "#7fb4dd"; // drying / very shallow — darkest blue
    let land = "#d8c89a"; // S-52 yellow-tan land
    let urban = "#c9b885"; // built-up areas, slightly darker than land
    let coastline = "#5a5042";
    let contour = "#8fb0cb";

    let depth = json!(["coalesce", ["get", "DRVAL1"], 9999]);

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
        "layers": [
            // Solid water backdrop so areas with no depth polygon still read as sea.
            {
                "id": "background-water",
                "type": "background",
                "paint": { "background-color": deep_water }
            },
            // Depth areas, shaded by the shallower edge (DRVAL1, metres; missing
            // counts as deep). One layer per band because QGIS drops the colours
            // of a `step` expression. Shallower bands draw on top.
            depth_band("deep", deep_water, json!([">=", depth, 10])),
            depth_band("medium", medium_water, json!(["all", [">=", depth, 5], ["<", depth, 10]])),
            depth_band("shallow", shallow_water, json!(["all", [">=", depth, 2], ["<", depth, 5]])),
            // Drying / very shallow.
            depth_band("very-shallow", very_shallow, json!(["<", depth, 2])),
            // Land.
            {
                "id": "land-areas",
                "type": "fill",
                "source": SOURCE,
                "source-layer": "land_areas",
                "paint": { "fill-color": land }
            },
            {
                "id": "built-up-areas",
                "type": "fill",
                "source": SOURCE,
                "source-layer": "built_up_areas",
                "paint": { "fill-color": urban }
            },
            // Administrative / regulatory area limits are boundaries, not land —
            // draw them as thin outlines, never as a fill wash over the water.
            {
                "id": "harbour-areas",
                "type": "line",
                "source": SOURCE,
                "source-layer": "harbour_areas",
                "paint": { "line-color": "#888066", "line-width": 0.6, "line-opacity": 0.6 }
            },
            {
                "id": "restricted-areas",
                "type": "line",
                "source": SOURCE,
                "source-layer": "restricted_areas",
                "paint": { "line-color": "#b03060", "line-width": 0.8, "line-dasharray": [2, 2], "line-opacity": 0.7 }
            },
            {
                "id": "caution-areas",
                "type": "line",
                "source": SOURCE,
                "source-layer": "caution_areas",
                "paint": { "line-color": "#b08000", "line-width": 0.8, "line-dasharray": [2, 2], "line-opacity": 0.7 }
            },
            {
                "id": "sea-areas",
                "type": "line",
                "source": SOURCE,
                "source-layer": "sea_areas",
                "paint": { "line-color": "#6a8fae", "line-width": 0.5, "line-opacity": 0.4 }
            },
            // Depth contours.
            {
                "id": "depth-contours",
                "type": "line",
                "source": SOURCE,
                "source-layer": "depth_contours",
                "paint": { "line-color": contour, "line-width": 0.6, "line-opacity": 0.7 }
            },
            // Coastline on top of the fills.
            {
                "id": "coastlines",
                "type": "line",
                "source": SOURCE,
                "source-layer": "coastlines",
                "paint": { "line-color": coastline, "line-width": 1.2 }
            },
            // Navigation / recommended tracks.
            {
                "id": "navigation-lines",
                "type": "line",
                "source": SOURCE,
                "source-layer": "navigation_lines",
                "paint": { "line-color": "#b03060", "line-width": 0.8, "line-dasharray": [3, 2] }
            },
            {
                "id": "recommended-tracks",
                "type": "line",
                "source": SOURCE,
                "source-layer": "recommended_tracks",
                "paint": { "line-color": "#b03060", "line-width": 1.0 }
            },
            // Depths in metres. Where they collide the shallower one is kept.
            {
                "id": "soundings",
                "type": "symbol",
                "source": SOURCE,
                "source-layer": "soundings",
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
                "source-layer": "underwater_rocks",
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
                "source-layer": "obstructions",
                "paint": { "circle-radius": 2.5, "circle-color": "#7a1020" }
            },
            // Aids to navigation.
            {
                "id": "lateral-buoys",
                "type": "circle",
                "source": SOURCE,
                "source-layer": "lateral_buoys",
                "paint": {
                    "circle-radius": 3.0,
                    "circle-color": [
                        "match", ["get", "COLOUR"],
                        "3", "#c01010",  // red
                        "4", "#1a7f1a",  // green
                        "#d0b000"
                    ],
                    "circle-stroke-color": "#000000",
                    "circle-stroke-width": 0.6
                }
            },
            {
                "id": "special-beacons",
                "type": "circle",
                "source": SOURCE,
                "source-layer": "special_purpose_beacons",
                "paint": {
                    "circle-radius": 2.5,
                    "circle-color": "#d0b000",
                    "circle-stroke-color": "#000000",
                    "circle-stroke-width": 0.6
                }
            },
            {
                "id": "lights",
                "type": "circle",
                "source": SOURCE,
                "source-layer": "navigational_lights",
                "paint": {
                    "circle-radius": 3.5,
                    "circle-color": "#ff00ff",
                    "circle-opacity": 0.8,
                    "circle-stroke-color": "#ffffff",
                    "circle-stroke-width": 0.6
                }
            }
        ]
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
            .filter(|l| l["source-layer"] == "depth_areas")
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
                ("depth-areas-deep", "#e8f3fb"),
                ("depth-areas-medium", "#cfe6f6"),
                ("depth-areas-shallow", "#a9d0ec"),
                ("depth-areas-very-shallow", "#7fb4dd"),
            ]
        );
    }
}
