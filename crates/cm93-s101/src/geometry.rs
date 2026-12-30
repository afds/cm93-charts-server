//! CM93 geometry as S-101 spatial records. Both share edges between features, so
//! each CM93 vector record becomes one curve, used by all that refer to it.

use std::collections::HashMap;

use cm93_decode::{Cell, Feature, FeatureGeometryRef, Point2D};
use cm93_normalize::{position, sounding_depth};

use crate::dataset::{
    COORDINATE_FACTOR, Curve, DEPTH_FACTOR, Dataset, Point, Position, RecordType, SpatialRef,
};

/// Records are limited to 99 999 bytes; these many coordinates stay below it.
const MAX_CURVE_POINTS: usize = 10_000;
const MAX_SOUNDINGS: usize = 8_000;
const CELL_EDGE: u16 = u16::MAX;

/// The polygon of an area, in raw cell coordinates, for telling what lies in it.
#[derive(Debug, Clone, Default)]
pub struct Area {
    pub rings: Vec<Vec<Point2D>>,
}

/// Builds the spatial records of one cell.
pub struct Geometry<'a> {
    cell: &'a Cell,
    points: HashMap<Point2D16, u32>,
    /// The curves of a vector record: several if it is long.
    records: HashMap<u16, Vec<u32>>,
    composites: HashMap<Vec<SpatialRef>, u32>,
    surfaces: HashMap<Vec<SpatialRef>, u32>,
    /// Curves along the edge of the cell.
    edge: Vec<bool>,
    /// Rings that did not close, and so were left out.
    pub open_rings: usize,
}

type Point2D16 = (u16, u16);

fn key(p: Point2D) -> Point2D16 {
    (p.x, p.y)
}

impl<'a> Geometry<'a> {
    pub fn new(cell: &'a Cell) -> Self {
        Geometry {
            cell,
            points: HashMap::new(),
            records: HashMap::new(),
            composites: HashMap::new(),
            surfaces: HashMap::new(),
            edge: Vec::new(),
            open_rings: 0,
        }
    }

    fn position(&self, p: Point2D) -> Position {
        let at = position(self.cell, p);
        Position {
            lon: (snap_to_antimeridian(at.lon) * COORDINATE_FACTOR).round() as i32,
            lat: (at.lat * COORDINATE_FACTOR).round() as i32,
        }
    }

    fn point(&mut self, p: Point2D, out: &mut Dataset) -> u32 {
        if let Some(&id) = self.points.get(&key(p)) {
            return id;
        }
        out.points.push(Point {
            position: self.position(p),
            approximate: false,
        });
        let id = out.points.len() as u32;
        self.points.insert(key(p), id);
        id
    }

    pub fn point_feature(&mut self, feature: &Feature, out: &mut Dataset) -> Vec<SpatialRef> {
        let raw = feature
            .point2d_index
            .and_then(|i| self.cell.point2d_records.get(i as usize));
        raw.map(|&p| SpatialRef {
            record: RecordType::Point,
            id: self.point(p, out),
            reversed: false,
        })
        .into_iter()
        .collect()
    }

    pub fn soundings(&mut self, feature: &Feature, out: &mut Dataset) -> Vec<SpatialRef> {
        let Some(record) = feature
            .point3d_index
            .and_then(|i| self.cell.point3d_records.get(i as usize))
        else {
            return Vec::new();
        };
        let mut refs = Vec::new();
        for part in record.points.chunks(MAX_SOUNDINGS) {
            let soundings = part
                .iter()
                .map(|p| {
                    let depth = sounding_depth(p.z) * DEPTH_FACTOR;
                    let at = self.position(Point2D { x: p.x, y: p.y });
                    (at, depth.round() as i32)
                })
                .collect();
            out.multipoints.push(soundings);
            refs.push(SpatialRef {
                record: RecordType::MultiPoint,
                id: out.multipoints.len() as u32,
                reversed: false,
            });
        }
        refs
    }

    /// The curves of a vector record, in the direction it is stored in.
    fn curves(&mut self, record: u16, out: &mut Dataset) -> Vec<u32> {
        if let Some(curves) = self.records.get(&record) {
            return curves.clone();
        }
        let mut points: Vec<Point2D> = match self.cell.vector_records.get(record as usize) {
            Some(v) => v.points.clone(),
            None => Vec::new(),
        };
        points.dedup();
        let mut ids = Vec::new();
        let mut start = 0;
        while start + 1 < points.len() {
            let end = (start + MAX_CURVE_POINTS - 1).min(points.len() - 1);
            ids.push(self.curve(&points[start..=end], out));
            start = end;
        }
        self.records.insert(record, ids.clone());
        ids
    }

    fn curve(&mut self, points: &[Point2D], out: &mut Dataset) -> u32 {
        let (first, last) = (points[0], points[points.len() - 1]);
        self.edge
            .push(points.windows(2).all(|p| runs_along_edge(p[0], p[1])));
        let begin = self.point(first, out);
        let end = self.point(last, out);
        out.curves.push(Curve {
            begin,
            end,
            coordinates: points.iter().map(|&p| self.position(p)).collect(),
            approximate: false,
        });
        out.curves.len() as u32
    }

    /// The ends of a vector record as `r` runs along it.
    fn ends(&self, r: FeatureGeometryRef) -> Option<(Point2D16, Point2D16)> {
        let points = &self
            .cell
            .vector_records
            .get(r.record_index as usize)?
            .points;
        let (first, last) = (key(*points.first()?), key(*points.last()?));
        Some(if is_reversed(r) {
            (last, first)
        } else {
            (first, last)
        })
    }

    /// The curves of `chain` one after the other, as one reference.
    fn chain(&mut self, chain: &[FeatureGeometryRef], out: &mut Dataset) -> Option<SpatialRef> {
        let mut parts = Vec::with_capacity(chain.len());
        for &r in chain {
            let curves = self.curves(r.record_index, out);
            let reference = |id| SpatialRef {
                record: RecordType::Curve,
                id,
                reversed: is_reversed(r),
            };
            if is_reversed(r) {
                parts.extend(curves.into_iter().rev().map(reference));
            } else {
                parts.extend(curves.into_iter().map(reference));
            }
        }
        match parts.len() {
            0 => None,
            1 => Some(parts[0]),
            _ => {
                let id = *self.composites.entry(parts).or_insert_with_key(|parts| {
                    out.composites.push(parts.clone());
                    out.composites.len() as u32
                });
                Some(SpatialRef {
                    record: RecordType::CompositeCurve,
                    id,
                    reversed: false,
                })
            }
        }
    }

    pub fn line(&mut self, feature: &Feature, out: &mut Dataset) -> Vec<SpatialRef> {
        let refs: Vec<_> = feature
            .geometry_refs
            .iter()
            .copied()
            .filter(|&r| self.ends(r).is_some())
            .collect();
        // One reference per stretch without a gap.
        let mut lines = Vec::new();
        let mut start = 0;
        for i in 1..=refs.len() {
            let connected = i < refs.len()
                && self.ends(refs[i - 1]).map(|e| e.1) == self.ends(refs[i]).map(|e| e.0);
            if !connected {
                lines.extend(self.chain(&refs[start..i], out));
                start = i;
            }
        }
        lines
    }

    /// The surface of an area, and its polygon.
    pub fn surface(&mut self, feature: &Feature, out: &mut Dataset) -> (Vec<SpatialRef>, Area) {
        let mut rings = Vec::new();
        let mut area = Area::default();
        let mut chain: Vec<FeatureGeometryRef> = Vec::new();
        let mut start = None;
        for &r in &feature.geometry_refs {
            let Some((from, to)) = self.ends(r) else {
                continue;
            };
            chain.push(r);
            if *start.get_or_insert(from) != to {
                continue;
            }
            start = None;
            let ring = self.ring_points(&chain);
            let turns = signed_area(&ring);
            if turns != 0
                && let Some(mut reference) = self.chain(&chain, out)
            {
                // Outer rings run clockwise, holes against it.
                let clockwise = turns < 0;
                if clockwise != rings.is_empty() {
                    reference.reversed = !reference.reversed;
                }
                rings.push(reference);
                area.rings.push(ring);
            } else if rings.is_empty() {
                // Without its outer ring there is no area.
                return (Vec::new(), Area::default());
            }
            chain.clear();
        }
        if !chain.is_empty() {
            self.open_rings += 1;
        }
        if rings.is_empty() {
            return (Vec::new(), area);
        }
        let id = *self.surfaces.entry(rings).or_insert_with_key(|rings| {
            out.surfaces.push(rings.clone());
            out.surfaces.len() as u32
        });
        let surface = SpatialRef {
            record: RecordType::Surface,
            id,
            reversed: false,
        };
        (vec![surface], area)
    }

    fn ring_points(&self, chain: &[FeatureGeometryRef]) -> Vec<Point2D> {
        let mut ring: Vec<Point2D> = Vec::new();
        for &r in chain {
            let points = &self.cell.vector_records[r.record_index as usize].points;
            if is_reversed(r) {
                ring.extend(points.iter().rev());
            } else {
                ring.extend(points);
            }
        }
        ring.dedup();
        ring
    }

    /// The numbers of the curves `geometry` is made of.
    fn curves_of(geometry: &[SpatialRef], out: &Dataset) -> Vec<u32> {
        let mut found = Vec::new();
        let mut open = geometry.to_vec();
        while let Some(r) = open.pop() {
            match r.record {
                RecordType::Curve => found.push(r.id),
                RecordType::CompositeCurve => {
                    open.extend(&out.composites[r.id as usize - 1]);
                }
                RecordType::Surface => open.extend(&out.surfaces[r.id as usize - 1]),
                _ => {}
            }
        }
        found.sort_unstable();
        found
    }

    /// The curves of `geometry` that lie on the edge of the cell.
    pub fn on_edge(&self, geometry: &[SpatialRef], out: &Dataset) -> Vec<u32> {
        let mut curves = Self::curves_of(geometry, out);
        curves.retain(|&id| self.edge[id as usize - 1]);
        curves
    }

    /// Mark the positions `geometry` is made of as approximate.
    pub fn mark_approximate(geometry: &[SpatialRef], out: &mut Dataset) {
        for id in Self::curves_of(geometry, out) {
            out.curves[id as usize - 1].approximate = true;
        }
        for r in geometry {
            if r.record == RecordType::Point {
                out.points[r.id as usize - 1].approximate = true;
            }
        }
    }
}

/// CM93's projection puts the edge of a cell at 180° a little beyond it.
fn snap_to_antimeridian(lon: f64) -> f64 {
    let is_edge = (lon.abs() - 180.0).abs() < 1e-5;
    if is_edge { lon.round() } else { lon }
}

/// Whether the segment from `a` to `b` lies on a side of the cell.
fn runs_along_edge(a: Point2D, b: Point2D) -> bool {
    let is_edge = |v: u16| v == 0 || v == CELL_EDGE;
    a.x == b.x && is_edge(a.x) || a.y == b.y && is_edge(a.y)
}

fn is_reversed(r: FeatureGeometryRef) -> bool {
    r.segment_usage & 4 != 0
}

/// Twice the area, positive if the ring runs anticlockwise.
fn signed_area(ring: &[Point2D]) -> i64 {
    let pairs = ring.iter().zip(ring.iter().cycle().skip(1));
    pairs
        .map(|(a, b)| i64::from(a.x) * i64::from(b.y) - i64::from(b.x) * i64::from(a.y))
        .sum()
}

/// Areas with a value each, for looking up what lies where.
pub struct AreaIndex<T> {
    areas: Vec<(Area, T)>,
    /// For each square of a grid over the cell, the areas that may reach it.
    grid: Vec<Vec<u32>>,
}

const GRID: usize = 64;
const GRID_SHIFT: u32 = 10;

impl<T> AreaIndex<T> {
    pub fn new(areas: Vec<(Area, T)>) -> Self {
        let mut grid = vec![Vec::new(); GRID * GRID];
        for (i, (area, _)) in areas.iter().enumerate() {
            let Some(outer) = area.rings.first() else {
                continue;
            };
            let range = |axis: fn(&Point2D) -> u16| {
                let values = outer.iter().map(axis);
                let (low, high) =
                    values.fold((u16::MAX, 0), |(low, high), v| (low.min(v), high.max(v)));
                (low >> GRID_SHIFT) as usize..=(high >> GRID_SHIFT) as usize
            };
            for y in range(|p| p.y) {
                for x in range(|p| p.x) {
                    grid[y * GRID + x].push(i as u32);
                }
            }
        }
        AreaIndex { areas, grid }
    }

    /// The values of the areas `p` lies in.
    pub fn at(&self, p: Point2D) -> impl Iterator<Item = &T> {
        let square = (p.y >> GRID_SHIFT) as usize * GRID + (p.x >> GRID_SHIFT) as usize;
        self.grid[square].iter().filter_map(move |&i| {
            let (area, value) = &self.areas[i as usize];
            contains(area, p).then_some(value)
        })
    }
}

/// Whether `p` lies in `area` (on its edge: either way).
fn contains(area: &Area, p: Point2D) -> bool {
    let mut inside = false;
    let (px, py) = (i64::from(p.x), i64::from(p.y));
    for ring in &area.rings {
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (ax, ay) = (i64::from(a.x), i64::from(a.y));
            let (bx, by) = (i64::from(b.x), i64::from(b.y));
            if (ay > py) != (by > py) {
                let side = (px - ax) * (by - ay) - (py - ay) * (bx - ax);
                inside ^= (side < 0) == (by > ay);
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm93_decode::VectorRecord;

    fn p(x: u16, y: u16) -> Point2D {
        Point2D { x, y }
    }

    fn cell(records: &[&[(u16, u16)]]) -> Cell {
        Cell {
            transform_x_rate: 1.0,
            transform_y_rate: 1.0,
            vector_records: records
                .iter()
                .map(|points| VectorRecord {
                    points: points.iter().map(|&(x, y)| p(x, y)).collect(),
                    ..VectorRecord::default()
                })
                .collect(),
            ..Cell::default()
        }
    }

    fn using(refs: &[(u16, u8)]) -> Feature {
        Feature {
            geometry_refs: refs
                .iter()
                .map(|&(record_index, segment_usage)| FeatureGeometryRef {
                    record_index,
                    segment_usage,
                })
                .collect(),
            ..Feature::default()
        }
    }

    #[test]
    fn neighbours_share_the_curve_between_them() {
        let cell = cell(&[
            &[(10, 10), (10, 20)],
            &[(10, 20), (5, 15), (10, 10)],
            &[(10, 20), (15, 15), (10, 10)],
        ]);
        let mut out = Dataset::default();
        let mut geometry = Geometry::new(&cell);
        let (left, _) = geometry.surface(&using(&[(0, 0), (1, 0)]), &mut out);
        let (right, _) = geometry.surface(&using(&[(0, 0), (2, 0)]), &mut out);
        assert_eq!((left.len(), right.len()), (1, 1));
        assert_eq!((out.curves.len(), out.points.len()), (3, 2));
        // The left one runs anticlockwise as CM93 has it, so it is turned round.
        assert!(out.surfaces[0][0].reversed);
        assert!(!out.surfaces[1][0].reversed);
    }

    #[test]
    fn hole_runs_against_its_outer_ring() {
        let outer: &[(u16, u16)] = &[(0, 0), (0, 90), (90, 90), (90, 0), (0, 0)];
        let hole: &[(u16, u16)] = &[(10, 10), (10, 20), (20, 20), (10, 10)];
        let cell = cell(&[outer, hole]);
        let mut out = Dataset::default();
        let (_, area) = Geometry::new(&cell).surface(&using(&[(0, 0), (1, 2)]), &mut out);
        let reversed: Vec<_> = out.surfaces[0].iter().map(|r| r.reversed).collect();
        assert_eq!(reversed, [false, true]);

        let index = AreaIndex::new(vec![(area, "sea")]);
        assert_eq!(index.at(p(50, 50)).collect::<Vec<_>>(), [&"sea"]);
        assert_eq!(index.at(p(12, 18)).count(), 0);
        assert_eq!(index.at(p(95, 50)).count(), 0);
    }

    #[test]
    fn line_with_a_gap_has_two_parts() {
        let cell = cell(&[
            &[(0, 5), (1, 6)],
            &[(3, 3), (1, 6)],
            &[(8, 8), (9, 9), (9, 9)],
        ]);
        let mut out = Dataset::default();
        let line = Geometry::new(&cell).line(&using(&[(0, 0), (1, 4), (2, 0)]), &mut out);
        let records: Vec<_> = line.iter().map(|r| r.record).collect();
        assert_eq!(records, [RecordType::CompositeCurve, RecordType::Curve]);
        assert_eq!(out.curves[2].coordinates.len(), 2);
    }

    #[test]
    fn long_curve_is_split_where_its_parts_meet() {
        let points: Vec<_> = (0..25_000).map(|i| (i, i % 7)).collect();
        let cell = cell(&[&points]);
        let mut out = Dataset::default();
        Geometry::new(&cell).line(&using(&[(0, 0)]), &mut out);
        assert_eq!(out.curves.len(), 3);
        assert_eq!(out.curves[0].end, out.curves[1].begin);
        let total: usize = out.curves.iter().map(|c| c.coordinates.len()).sum();
        assert_eq!(total, 25_000 + 2);
    }

    #[test]
    fn curve_on_the_edge_of_the_cell_is_found() {
        let cell = cell(&[&[(0, 5), (0, 60)], &[(0, 60), (30, 30), (0, 5)]]);
        let mut out = Dataset::default();
        let mut geometry = Geometry::new(&cell);
        let (surface, _) = geometry.surface(&using(&[(0, 0), (1, 0)]), &mut out);
        assert_eq!(geometry.on_edge(&surface, &out), [1]);
    }

    #[test]
    fn edge_of_the_cell_turns_its_corners() {
        let at = |x, y| Point2D { x, y };
        assert!(runs_along_edge(at(CELL_EDGE, 900), at(CELL_EDGE, 0)));
        assert!(runs_along_edge(at(CELL_EDGE, 0), at(20, 0)));
        assert!(!runs_along_edge(at(CELL_EDGE, 900), at(900, 0)));
    }

    #[test]
    fn edge_of_the_world_is_180_degrees() {
        assert_eq!(snap_to_antimeridian(-180.0000016), -180.0);
        assert_eq!(snap_to_antimeridian(179.999), 179.999);
        assert_eq!(snap_to_antimeridian(190.0), 190.0);
    }
}
