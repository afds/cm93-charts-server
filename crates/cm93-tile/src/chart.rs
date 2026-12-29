//! Chart tiles for the server: clipped geometry, quilted across scale bands.
//!
//! The batch path ([`crate::encode_tile`]) moves vertices outside a tile onto its edge.
//! That bends lines crossing the edge and draws false ones along it. Here geometry is
//! cut at the tile edge instead (with a small margin, so clients never draw the cut
//! itself).
//!
//! Quilting: a tile is filled from the finest scale band first. Coarser bands
//! only add what lies in the area no finer band covers. A band covers the area
//! of its land and water polygons ([`FILL_CLASSES`]), which together make up
//! what CM93 says the band charts (`_m_sor`).
//!
//! Layers are named by S-57 object class (`DEPARE`, `BOYLAT`), which is what
//! Freeboard-SK's S-52 renderer looks for.

use std::collections::BTreeMap;
use std::sync::Arc;

use cm93_normalize::{Attribute, Geometry, LonLat, NormalizedFeature};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::string::clip::{ClipRule, IntClip};

use crate::geometry::{
    LINE_TO_ID, emit_close_path, encode_command, encode_move_to, to_command_count, zigzag_encode,
};
use crate::index::TileCoordinate;
use crate::layer::{TileLayerFeature, build_tile_layer};
use crate::vector_tile::{Tile, tile::GeomType};

/// Tile grid size (the MVT default).
const EXTENT: i32 = 4096;
/// How far geometry reaches past the tile edge, in grid units.
const MARGIN: i32 = 64;
/// The tile with its margin, as `[min_x, min_y, max_x, max_y]`.
const WHOLE_TILE: [i32; 4] = [-MARGIN, -MARGIN, EXTENT + MARGIN, EXTENT + MARGIN];
/// Classes whose polygons mark an area as charted by a band.
const FILL_CLASSES: [&str; 3] = ["DEPARE", "DRGARE", "LNDARE"];

/// A point in Web Mercator, as a fraction of the world's width. `x` leaves
/// `0..1` where a feature continues across the antimeridian.
type WorldPoint = [f64; 2];
type Path = Vec<IntPoint<i32>>;
/// An outer ring followed by its holes. Outer rings have positive shoelace
/// area in tile coordinates, which is what MVT asks for.
type Shape = Vec<Path>;

#[derive(Debug)]
enum WorldGeometry {
    Point(WorldPoint),
    Line(Vec<WorldPoint>),
    Polygon(Vec<Vec<WorldPoint>>),
}

/// A feature projected once, so that rendering a tile only has to scale it.
#[derive(Debug)]
pub struct ChartFeature {
    /// The class name. S-52 renderers find their rules by it.
    layer: String,
    attributes: Vec<Attribute>,
    geometry: WorldGeometry,
    /// `[min_x, min_y, max_x, max_y]` in world units.
    bounds: [f64; 4],
    /// Marks its area as charted (see [`FILL_CLASSES`]).
    fills: bool,
    /// False for CM93 bookkeeping objects, which are no reason to send a tile.
    drawable: bool,
}

impl ChartFeature {
    /// Project a normalized feature; `None` when it has no geometry.
    pub fn new(feature: NormalizedFeature) -> Option<Self> {
        let name = &feature.class_name;
        let fills = FILL_CLASSES.contains(&name.as_str());
        let drawable = !(name.is_empty()
            || name.starts_with("M_")
            || name.starts_with('_')
            || name.starts_with('$'));

        let geometry = match feature.geometry {
            Geometry::None => return None,
            Geometry::Point(p) => WorldGeometry::Point(project(&p)),
            Geometry::Point3D(p) => WorldGeometry::Point(project(&LonLat {
                lon: p.lon,
                lat: p.lat,
            })),
            Geometry::Line(line) => WorldGeometry::Line(line.points.iter().map(project).collect()),
            Geometry::Polygon(polygon) => WorldGeometry::Polygon(
                polygon
                    .rings
                    .iter()
                    .map(|ring| ring.points.iter().map(project).collect())
                    .collect(),
            ),
        };
        let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut grow = |p: &WorldPoint| {
            bounds[0] = bounds[0].min(p[0]);
            bounds[1] = bounds[1].min(p[1]);
            bounds[2] = bounds[2].max(p[0]);
            bounds[3] = bounds[3].max(p[1]);
        };
        match &geometry {
            WorldGeometry::Point(p) => grow(p),
            WorldGeometry::Line(points) => points.iter().for_each(&mut grow),
            WorldGeometry::Polygon(rings) => rings.iter().flatten().for_each(&mut grow),
        }

        Some(ChartFeature {
            layer: if feature.class_name.is_empty() {
                feature.class_code
            } else {
                feature.class_name
            },
            attributes: feature.attributes,
            geometry,
            bounds,
            fills,
            drawable,
        })
    }
}

/// Project to Web Mercator world units.
fn project(p: &LonLat) -> WorldPoint {
    const MAX_LAT: f64 = 85.051_128_779_806_59;
    let lat = p.lat.clamp(-MAX_LAT, MAX_LAT).to_radians();
    let mercator = (std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln();
    [
        (p.lon + 180.0) / 360.0,
        (1.0 - mercator / std::f64::consts::PI) / 2.0,
    ]
}

/// A feature's geometry in tile coordinates, cut to the tile.
enum TileGeometry {
    Point(IntPoint<i32>),
    Lines(Vec<Path>),
    Polygon(Vec<Shape>),
}

/// An encoded feature. `source` is its band, cell and position, because the
/// feature itself cannot be borrowed while more bands are being loaded.
struct Drawn {
    source: (usize, usize, usize),
    geometry_type: GeomType,
    commands: Vec<u32>,
}

/// The part of the tile no band has charted yet.
struct Gap {
    shapes: Vec<Shape>,
}

/// A [`Gap`] split into quarters until each piece is simple, so that cutting a
/// feature to it only involves the pieces nearby. A coastline-shaped gap has
/// thousands of vertices, and thousands of features may need cutting.
enum GapTree {
    Empty,
    Full([i32; 4]),
    Piece([i32; 4], Vec<Shape>),
    Quarters([i32; 4], Box<[GapTree; 4]>),
}

/// Encode one tile from `bands`, finest first. Each band is the features of
/// its cells. Bands are pulled only while part of the tile is still uncharted.
/// Returns `None` when no band draws anything.
pub fn encode_chart_tile(
    tile: TileCoordinate,
    bands: impl IntoIterator<Item = Vec<Arc<Vec<ChartFeature>>>>,
) -> Option<Tile> {
    // Keep the bands alive: the layers borrow their attributes.
    let mut loaded: Vec<Vec<Arc<Vec<ChartFeature>>>> = Vec::new();
    let mut drawn: Vec<Drawn> = Vec::new();
    let mut gap: Option<Gap> = None;
    let mut any_drawable = false;

    for band in bands {
        let mut fills: Vec<Shape> = Vec::new();
        let gap_tree = gap.as_ref().map(Gap::tree);
        for (cell_index, cell) in band.iter().enumerate() {
            for (feature_index, feature) in cell.iter().enumerate() {
                // A feature may reach the tile from across the antimeridian.
                for turn in [0.0, 1.0, -1.0] {
                    let Some(mut geometry) = cut_to_tile(feature, &tile, turn) else {
                        continue;
                    };
                    if let (true, TileGeometry::Polygon(shapes)) = (feature.fills, &geometry) {
                        fills.extend(shapes.iter().cloned());
                    }
                    if let Some(gap) = &gap_tree {
                        let Some(kept) = gap.keep(geometry) else {
                            continue;
                        };
                        geometry = kept;
                    }
                    any_drawable |= feature.drawable;
                    let (geometry_type, commands) = encode(&geometry);
                    drawn.push(Drawn {
                        source: (loaded.len(), cell_index, feature_index),
                        geometry_type,
                        commands,
                    });
                }
            }
        }
        loaded.push(band);

        let rest = gap.unwrap_or_else(Gap::whole_tile).without(&fills);
        if rest.shapes.is_empty() {
            break;
        }
        gap = Some(rest);
    }

    if !any_drawable {
        return None;
    }

    // Sorted layers keep the output deterministic.
    let mut layers: BTreeMap<&str, Vec<TileLayerFeature>> = BTreeMap::new();
    for d in drawn {
        let (band, cell, source_index) = d.source;
        let feature = &loaded[band][cell][source_index];
        layers
            .entry(&feature.layer)
            .or_default()
            .push(TileLayerFeature {
                source_index,
                geometry_type: d.geometry_type,
                attributes: &feature.attributes,
                geometry_commands: d.commands,
                geometry_is_empty: false,
                geometry_is_degenerate: false,
            });
    }
    let mut out = Tile::default();
    for (name, features) in &layers {
        build_tile_layer(&mut out, EXTENT as u32, name, features, |_| {});
    }
    // An index means nothing outside its cell, and Freeboard-SK shows no details for
    // features that have a numeric id.
    for feature in out.layers.iter_mut().flat_map(|l| &mut l.features) {
        feature.id = None;
    }
    Some(out)
}

impl Gap {
    fn whole_tile() -> Self {
        Gap {
            shapes: vec![rectangle(&WHOLE_TILE)],
        }
    }

    /// The gap left once `fills` are charted too. Drops what is not worth
    /// filling: rounding slivers between neighbouring cells, and shapes
    /// entirely in the margin.
    fn without(self, fills: &[Shape]) -> Self {
        if fills.is_empty() {
            return self;
        }
        let mut shapes = Overlay::from_subj_and_clip(&self.shapes, fills)
            .overlay(OverlayRule::Difference, FillRule::NonZero);
        shapes.retain(|shape| {
            overlaps(&path_bounds(&shape[0]), &[1, 1, EXTENT - 1, EXTENT - 1])
                && mean_width(shape) > 2.0
        });
        Gap { shapes }
    }

    fn tree(&self) -> GapTree {
        GapTree::new(WHOLE_TILE, self.shapes.clone())
    }
}

impl GapTree {
    /// `shapes` must lie inside `bounds`.
    fn new(bounds: [i32; 4], shapes: Vec<Shape>) -> Self {
        const SIMPLE: usize = 32;
        const SMALLEST: i32 = 64;

        let [x0, y0, x1, y1] = bounds;
        if shapes.is_empty() {
            return GapTree::Empty;
        }
        let area: i64 = shapes.iter().flatten().map(doubled_area).sum();
        if area == 2 * (x1 - x0) as i64 * (y1 - y0) as i64 {
            return GapTree::Full(bounds);
        }
        let vertices: usize = shapes.iter().flatten().map(Vec::len).sum();
        if vertices <= SIMPLE || x1 - x0 <= SMALLEST {
            return GapTree::Piece(bounds, shapes);
        }
        let (x, y) = ((x0 + x1) / 2, (y0 + y1) / 2);
        let quarters = [
            [x0, y0, x, y],
            [x, y0, x1, y],
            [x0, y, x, y1],
            [x, y, x1, y1],
        ];
        GapTree::Quarters(
            bounds,
            Box::new(quarters.map(|quarter| {
                let shapes = Overlay::from_subj_and_clip(&shapes, &rectangle(&quarter))
                    .overlay(OverlayRule::Intersect, FillRule::NonZero);
                GapTree::new(quarter, shapes)
            })),
        )
    }

    /// Collect the pieces that could matter for something within `area`.
    fn near(&self, area: &[i32; 4], pieces: &mut Vec<Shape>) {
        match self {
            GapTree::Empty => {}
            GapTree::Full(bounds) => {
                if overlaps(bounds, area) {
                    pieces.push(rectangle(bounds));
                }
            }
            GapTree::Piece(bounds, shapes) => {
                if overlaps(bounds, area) {
                    pieces.extend(shapes.iter().cloned());
                }
            }
            GapTree::Quarters(bounds, quarters) => {
                if overlaps(bounds, area) {
                    quarters.iter().for_each(|q| q.near(area, pieces));
                }
            }
        }
    }

    /// The part of `geometry` inside the gap, or `None` if there is none.
    fn keep(&self, geometry: TileGeometry) -> Option<TileGeometry> {
        let near = |area: [i32; 4]| {
            let mut pieces = Vec::new();
            self.near(&area, &mut pieces);
            pieces
        };
        match geometry {
            TileGeometry::Point(p) => near([p.x, p.y, p.x, p.y])
                .iter()
                .any(|shape| contains(shape, p))
                .then_some(TileGeometry::Point(p)),
            TileGeometry::Lines(lines) => {
                let mut kept = Vec::new();
                for line in lines {
                    let gap = near(path_bounds(&line));
                    if !gap.is_empty() {
                        // An edge shared with the finer band is already drawn.
                        let rule = ClipRule {
                            invert: false,
                            boundary_included: false,
                        };
                        kept.extend(gap.clip_path(&line, FillRule::NonZero, rule));
                    }
                }
                kept.retain(|line| line.len() > 1);
                (!kept.is_empty()).then_some(TileGeometry::Lines(kept))
            }
            TileGeometry::Polygon(shapes) => {
                let mut kept = Vec::new();
                for shape in shapes {
                    let gap = near(path_bounds(&shape[0]));
                    if !gap.is_empty() {
                        kept.extend(
                            Overlay::from_subj_and_clip(&shape, &gap)
                                .overlay(OverlayRule::Intersect, FillRule::NonZero),
                        );
                    }
                }
                (!kept.is_empty()).then_some(TileGeometry::Polygon(kept))
            }
        }
    }
}

fn rectangle(&[x0, y0, x1, y1]: &[i32; 4]) -> Shape {
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    vec![corners.iter().map(|&(x, y)| IntPoint::new(x, y)).collect()]
}

/// Scale `feature` to `tile` and cut off what lies outside. `turn` shifts it by
/// whole worlds. Points belong to exactly one tile, so they get no margin.
fn cut_to_tile(feature: &ChartFeature, tile: &TileCoordinate, turn: f64) -> Option<TileGeometry> {
    let scale = (tile.z as f64).exp2() * EXTENT as f64;
    let origin = [
        tile.x as f64 * EXTENT as f64 - turn * scale,
        tile.y as f64 * EXTENT as f64,
    ];
    let to_tile = |p: &WorldPoint| [p[0] * scale - origin[0], p[1] * scale - origin[1]];

    let [min_x, min_y] = to_tile(&[feature.bounds[0], feature.bounds[1]]);
    let [max_x, max_y] = to_tile(&[feature.bounds[2], feature.bounds[3]]);
    let (lo, hi) = (-MARGIN as f64, (EXTENT + MARGIN) as f64);
    if max_x < lo || max_y < lo || min_x > hi || min_y > hi {
        return None;
    }

    match &feature.geometry {
        WorldGeometry::Point(p) => {
            let p = to_tile(p);
            let inside = |v: f64| (0.0..EXTENT as f64).contains(&v);
            (inside(p[0]) && inside(p[1])).then(|| TileGeometry::Point(round(p)))
        }
        WorldGeometry::Line(points) => {
            let lines = cut_line(points.iter().map(to_tile), lo, hi);
            (!lines.is_empty()).then_some(TileGeometry::Lines(lines))
        }
        WorldGeometry::Polygon(rings) => {
            let mut rings: Shape = rings
                .iter()
                .map(|ring| cut_ring(ring.iter().map(to_tile).collect(), lo, hi))
                .filter(|ring| ring.len() > 2)
                .collect();
            let shapes = match rings.len() {
                0 => return None,
                1 => {
                    let area = doubled_area(&rings[0]);
                    if area == 0 {
                        return None;
                    }
                    if area < 0 {
                        rings[0].reverse();
                    }
                    vec![rings]
                }
                // CM93 does not say which rings are holes; even-odd does.
                _ => Overlay::from_subj(&rings).overlay(OverlayRule::Subject, FillRule::EvenOdd),
            };
            (!shapes.is_empty()).then_some(TileGeometry::Polygon(shapes))
        }
    }
}

fn round(p: [f64; 2]) -> IntPoint<i32> {
    IntPoint::new(p[0].round() as i32, p[1].round() as i32)
}

/// Append `p` unless it repeats the last point.
fn push(path: &mut Path, p: IntPoint<i32>) {
    if path.last() != Some(&p) {
        path.push(p);
    }
}

/// Cut a line to the square `lo..=hi` (Liang–Barsky). A line that leaves and
/// returns comes back as several.
fn cut_line(points: impl Iterator<Item = [f64; 2]>, lo: f64, hi: f64) -> Vec<Path> {
    let mut lines = Vec::new();
    let mut current = Path::new();
    let mut previous: Option<[f64; 2]> = None;
    for b in points {
        let Some(a) = previous.replace(b) else {
            continue;
        };
        let d = [b[0] - a[0], b[1] - a[1]];
        let (mut enter, mut leave) = (0.0f64, 1.0f64);
        let mut visible = true;
        for axis in 0..2 {
            if d[axis] == 0.0 {
                visible &= (lo..=hi).contains(&a[axis]);
            } else {
                let (t0, t1) = ((lo - a[axis]) / d[axis], (hi - a[axis]) / d[axis]);
                enter = enter.max(t0.min(t1));
                leave = leave.min(t0.max(t1));
            }
        }
        if !visible || enter > leave {
            continue;
        }
        let at = |t: f64| round([a[0] + d[0] * t, a[1] + d[1] * t]);
        if enter > 0.0 {
            lines.push(std::mem::take(&mut current));
        }
        push(&mut current, at(enter));
        push(&mut current, at(leave));
        if leave < 1.0 {
            lines.push(std::mem::take(&mut current));
        }
    }
    lines.push(current);
    lines.retain(|line| line.len() > 1);
    lines
}

/// Cut a ring to the square `lo..=hi` (Sutherland–Hodgman). The result does not
/// repeat its first point.
fn cut_ring(mut ring: Vec<[f64; 2]>, lo: f64, hi: f64) -> Path {
    for (axis, limit, below) in [(0, lo, false), (0, hi, true), (1, lo, false), (1, hi, true)] {
        let inside = |p: &[f64; 2]| {
            if below {
                p[axis] <= limit
            } else {
                p[axis] >= limit
            }
        };
        if ring.iter().all(inside) {
            continue;
        }
        let mut cut = Vec::with_capacity(ring.len());
        for (i, b) in ring.iter().enumerate() {
            let a = &ring[(i + ring.len() - 1) % ring.len()];
            if inside(a) != inside(b) {
                let t = (limit - a[axis]) / (b[axis] - a[axis]);
                let mut p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                p[axis] = limit;
                cut.push(p);
            }
            if inside(b) {
                cut.push(*b);
            }
        }
        ring = cut;
    }
    let mut path = Path::with_capacity(ring.len());
    for p in ring {
        push(&mut path, round(p));
    }
    while path.len() > 1 && path.first() == path.last() {
        path.pop();
    }
    path
}

/// The closed ring's edges.
fn edges(path: &Path) -> impl Iterator<Item = (IntPoint<i32>, IntPoint<i32>)> + '_ {
    path.iter()
        .copied()
        .zip(path.iter().copied().cycle().skip(1))
}

/// Twice the shoelace area; positive for an MVT exterior ring.
fn doubled_area(path: &Path) -> i64 {
    edges(path)
        .map(|(a, b)| a.x as i64 * b.y as i64 - b.x as i64 * a.y as i64)
        .sum()
}

/// Rough width of a shape: that of a long rectangle of equal area and outline.
fn mean_width(shape: &Shape) -> f64 {
    let area: i64 = shape.iter().map(doubled_area).sum();
    let outline: f64 = shape
        .iter()
        .flat_map(edges)
        .map(|(a, b)| ((b.x - a.x) as f64).hypot((b.y - a.y) as f64))
        .sum();
    area.abs() as f64 / outline
}

fn path_bounds(path: &Path) -> [i32; 4] {
    path.iter()
        .fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        })
}

fn overlaps(a: &[i32; 4], b: &[i32; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

/// Even-odd point in polygon test.
fn contains(shape: &Shape, p: IntPoint<i32>) -> bool {
    shape
        .iter()
        .flat_map(edges)
        .filter(|(a, b)| {
            (a.y > p.y) != (b.y > p.y) && {
                let t = (p.y - a.y) as f64 / (b.y - a.y) as f64;
                (p.x as f64) < a.x as f64 + t * (b.x - a.x) as f64
            }
        })
        .count()
        % 2
        == 1
}

/// The MVT command stream: every line or ring starts with its own `MoveTo`.
fn encode(geometry: &TileGeometry) -> (GeomType, Vec<u32>) {
    let mut commands = Vec::new();
    let mut cursor = IntPoint::new(0, 0);
    let mut path = |points: &[IntPoint<i32>], close: bool| {
        let first = points[0];
        encode_move_to(&mut commands, first.x - cursor.x, first.y - cursor.y);
        cursor = first;
        if points.len() > 1 {
            commands.push(encode_command(
                LINE_TO_ID,
                to_command_count(points.len() - 1),
            ));
            for p in &points[1..] {
                commands.push(zigzag_encode(p.x - cursor.x));
                commands.push(zigzag_encode(p.y - cursor.y));
                cursor = *p;
            }
        }
        if close {
            // ClosePath leaves the cursor on the ring's last vertex.
            emit_close_path(&mut commands);
        }
    };
    let geometry_type = match geometry {
        TileGeometry::Point(p) => {
            path(&[*p], false);
            GeomType::Point
        }
        TileGeometry::Lines(lines) => {
            lines.iter().for_each(|line| path(line, false));
            GeomType::Linestring
        }
        TileGeometry::Polygon(shapes) => {
            shapes.iter().flatten().for_each(|ring| path(ring, true));
            GeomType::Polygon
        }
    };
    (geometry_type, commands)
}
