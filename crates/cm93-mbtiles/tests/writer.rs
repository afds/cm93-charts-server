//! Unit tests for the MBTiles writer: schema, TMS flip, gzip round-trip, and
//! metadata, all without chart data.

use std::io::Read;

use cm93_mbtiles::{MbtilesOptions, MbtilesReader, MbtilesWriter};
use cm93_tile::TileCoordinate;

fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut d = flate2::read::GzDecoder::new(data);
    let mut out = Vec::new();
    d.read_to_end(&mut out).unwrap();
    out
}

fn temp_path(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("cm93-mbtiles-test-{tag}.mbtiles"));
    let _ = std::fs::remove_file(&p);
    p
}

#[test]
fn writes_and_reads_back_tile_with_tms_flip() {
    let path = temp_path("roundtrip");
    let coordinate = TileCoordinate { z: 4, x: 3, y: 5 };
    let payload = b"hello vector tile";

    {
        let mut w = MbtilesWriter::create(MbtilesOptions {
            output_path: path.clone(),
            ..Default::default()
        })
        .unwrap();
        w.record_layers(["depth_areas", "coastlines"]);
        w.put_tile(coordinate, payload).unwrap();
        w.finish().unwrap();
    }

    let r = MbtilesReader::open(&path).unwrap();
    assert_eq!(r.tile_count().unwrap(), 1);
    let gz = r
        .tile_gz(coordinate)
        .unwrap()
        .expect("tile present via XYZ lookup");
    assert_eq!(gunzip(&gz), payload);

    // The stored row must use the TMS y-coordinate (2^z - 1 - y).
    let conn = rusqlite_open(&path);
    let stored_row: i64 = conn
        .query_row("SELECT tile_row FROM tiles LIMIT 1;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored_row, (1 << 4) - 1 - 5);
}

#[test]
fn metadata_contains_vector_layers_and_bounds() {
    let path = temp_path("metadata");
    {
        let mut w = MbtilesWriter::create(MbtilesOptions {
            output_path: path.clone(),
            ..Default::default()
        })
        .unwrap();
        w.record_layers(["depth_areas"]);
        w.put_tile(TileCoordinate { z: 6, x: 10, y: 20 }, b"x")
            .unwrap();
        w.finish().unwrap();
    }
    let r = MbtilesReader::open(&path).unwrap();
    let meta = r.metadata().unwrap();
    assert_eq!(meta.get("format").map(String::as_str), Some("pbf"));
    assert_eq!(meta.get("version").map(String::as_str), Some("2"));
    assert_eq!(meta.get("type").map(String::as_str), Some("baselayer"));
    assert_eq!(meta.get("minzoom").map(String::as_str), Some("6"));
    assert_eq!(meta.get("maxzoom").map(String::as_str), Some("6"));
    let json = meta.get("json").expect("json metadata");
    assert!(json.contains(r#""vector_layers""#));
    assert!(json.contains(r#""id":"depth_areas""#));
    assert!(meta.contains_key("bounds"));
    assert!(meta.contains_key("center"));
}

#[test]
fn resume_mode_keeps_existing_tile() {
    let path = temp_path("resume");
    let coordinate = TileCoordinate { z: 2, x: 1, y: 1 };
    {
        let mut w = MbtilesWriter::create(MbtilesOptions {
            output_path: path.clone(),
            ..Default::default()
        })
        .unwrap();
        w.put_tile(coordinate, b"original").unwrap();
        w.finish().unwrap();
    }
    {
        let mut w = MbtilesWriter::create(MbtilesOptions {
            output_path: path.clone(),
            resume: true,
            ..Default::default()
        })
        .unwrap();
        // INSERT OR IGNORE: should not overwrite.
        w.put_tile(coordinate, b"replacement").unwrap();
        w.finish().unwrap();
    }
    let r = MbtilesReader::open(&path).unwrap();
    assert_eq!(
        gunzip(&r.tile_gz(coordinate).unwrap().unwrap()),
        b"original"
    );
}

fn rusqlite_open(path: &std::path::Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}
