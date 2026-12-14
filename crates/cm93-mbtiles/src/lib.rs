//! MBTiles 1.3 writer for CM93 vector tiles.
//!
//! Rust port of `src/cm93/mbtiles_sink.cpp`. Writes rendered tiles to a SQLite
//! `.mbtiles` bundle: the same schema and PRAGMAs as the C++, the same
//! XYZ→TMS y-flip on insert, gzip-compressed PBF payloads, batched
//! transactions, and the same metadata rows (including the `json`
//! `vector_layers` entry both Signal K plugins parse).
//!
//! Tiles are fed in as already-encoded protobuf bytes (from
//! [`cm93_tile::Tile::encode_to_vec`]); this crate owns gzip + persistence.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use cm93_tile::{GeoBounds, TileCoordinate, tile_bounds};
use flate2::Compression;
use flate2::write::GzEncoder;
use rusqlite::{Connection, params};

/// Failure modes for MBTiles writing.
#[derive(Debug, thiserror::Error)]
pub enum MbtilesError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
}

type Result<T> = std::result::Result<T, MbtilesError>;

/// Options for an [`MbtilesWriter`], mirroring `MbtilesTileSinkOptions`.
#[derive(Debug, Clone)]
pub struct MbtilesOptions {
    pub output_path: PathBuf,
    /// Extra metadata pairs; override the reserved fields below.
    pub metadata: BTreeMap<String, String>,
    pub name: String,
    pub description: String,
    pub format: String,
    pub generator: String,
    pub generator_options: String,
    /// Skip writing tiles whose row already exists (INSERT OR IGNORE).
    pub resume: bool,
    /// Tile inserts per SQL transaction.
    pub batch_size: usize,
}

impl Default for MbtilesOptions {
    fn default() -> Self {
        MbtilesOptions {
            output_path: PathBuf::new(),
            metadata: BTreeMap::new(),
            name: "cm93-tiler".to_string(),
            description: "CM93 vector tiles".to_string(),
            format: "pbf".to_string(),
            generator: "cm93-tiler".to_string(),
            generator_options: String::new(),
            resume: false,
            batch_size: 256,
        }
    }
}

/// Writes tiles to an MBTiles SQLite database. Call [`put_tile`](Self::put_tile)
/// for each rendered tile, then [`finish`](Self::finish) to flush the final
/// transaction and write metadata.
pub struct MbtilesWriter {
    conn: Connection,
    options: MbtilesOptions,
    layer_names: BTreeSet<String>,
    min_zoom: Option<u32>,
    max_zoom: Option<u32>,
    aggregate_bounds: Option<GeoBounds>,
    pending_in_transaction: usize,
    transaction_open: bool,
    tiles_written: u64,
    finished: bool,
}

impl MbtilesWriter {
    /// Open (creating if needed) the MBTiles file and initialize the schema.
    pub fn create(options: MbtilesOptions) -> Result<Self> {
        if options.output_path.as_os_str().is_empty() {
            return Err(MbtilesError::Invalid(
                "output_path must be non-empty".to_string(),
            ));
        }
        if let Some(parent) = options.output_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let mut options = options;
        if options.batch_size == 0 {
            options.batch_size = 256;
        }

        let conn = Connection::open(&options.output_path)?;
        // Match the C++ PRAGMAs for predictable bulk-write behavior.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;\
             PRAGMA synchronous=NORMAL;\
             PRAGMA temp_store=MEMORY;\
             PRAGMA cache_size=-65536;\
             PRAGMA wal_autocheckpoint=1000;",
        )?;

        let writer = MbtilesWriter {
            conn,
            options,
            layer_names: BTreeSet::new(),
            min_zoom: None,
            max_zoom: None,
            aggregate_bounds: None,
            pending_in_transaction: 0,
            transaction_open: false,
            tiles_written: 0,
            finished: false,
        };
        writer.init_schema()?;
        Ok(writer)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS metadata (\
               name TEXT PRIMARY KEY,\
               value TEXT\
             );\
             CREATE TABLE IF NOT EXISTS tiles (\
               zoom_level INTEGER NOT NULL,\
               tile_column INTEGER NOT NULL,\
               tile_row INTEGER NOT NULL,\
               tile_data BLOB,\
               PRIMARY KEY (zoom_level, tile_column, tile_row)\
             );\
             CREATE INDEX IF NOT EXISTS tile_index ON tiles (zoom_level, tile_column, tile_row);",
        )?;
        Ok(())
    }

    /// TMS y-coordinate for an XYZ tile (y=0 at south).
    fn tms_y(coordinate: &TileCoordinate) -> i64 {
        ((1i64) << coordinate.z) - 1 - coordinate.y as i64
    }

    /// Gzip-compress a payload with a gzip envelope, matching the C++
    /// `deflateInit2(... 15+16 ...)` default-compression call.
    fn gzip(payload: &[u8]) -> Result<Vec<u8>> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload)?;
        Ok(encoder.finish()?)
    }

    /// Register a layer name for the metadata `vector_layers` list. Call for
    /// each layer present in the tiles being written.
    pub fn record_layers<'a, I: IntoIterator<Item = &'a str>>(&mut self, names: I) {
        for n in names {
            self.layer_names.insert(n.to_string());
        }
    }

    /// Persist a single tile. `pbf` is the uncompressed vector-tile protobuf;
    /// it is gzipped here. The tile's layer names are recorded for metadata.
    pub fn put_tile(&mut self, coordinate: TileCoordinate, pbf: &[u8]) -> Result<()> {
        let compressed = Self::gzip(pbf)?;

        if !self.transaction_open {
            self.conn.execute_batch("BEGIN IMMEDIATE TRANSACTION;")?;
            self.transaction_open = true;
        }

        let sql = if self.options.resume {
            "INSERT OR IGNORE INTO tiles (zoom_level, tile_column, tile_row, tile_data) VALUES (?1, ?2, ?3, ?4);"
        } else {
            "INSERT OR REPLACE INTO tiles (zoom_level, tile_column, tile_row, tile_data) VALUES (?1, ?2, ?3, ?4);"
        };
        self.conn.execute(
            sql,
            params![
                coordinate.z,
                coordinate.x,
                Self::tms_y(&coordinate),
                compressed
            ],
        )?;

        self.update_aggregates(&coordinate);
        self.tiles_written += 1;
        self.pending_in_transaction += 1;
        if self.pending_in_transaction >= self.options.batch_size {
            self.commit()?;
        }
        Ok(())
    }

    fn commit(&mut self) -> Result<()> {
        if self.transaction_open {
            self.conn.execute_batch("COMMIT;")?;
            self.transaction_open = false;
            self.pending_in_transaction = 0;
        }
        Ok(())
    }

    fn update_aggregates(&mut self, coordinate: &TileCoordinate) {
        self.min_zoom = Some(self.min_zoom.map_or(coordinate.z, |m| m.min(coordinate.z)));
        self.max_zoom = Some(self.max_zoom.map_or(coordinate.z, |m| m.max(coordinate.z)));

        let b = tile_bounds(coordinate);
        match &mut self.aggregate_bounds {
            None => self.aggregate_bounds = Some(b),
            Some(agg) => {
                agg.west = agg.west.min(b.west);
                agg.south = agg.south.min(b.south);
                agg.east = agg.east.max(b.east);
                agg.north = agg.north.max(b.north);
            }
        }
    }

    /// Number of tile rows inserted (counts inserts, not unique rows).
    pub fn tiles_written(&self) -> u64 {
        self.tiles_written
    }

    fn write_metadata(&mut self) -> Result<()> {
        let mut rows: BTreeMap<String, String> = BTreeMap::new();
        rows.insert("name".into(), self.options.name.clone());
        rows.insert("description".into(), self.options.description.clone());
        rows.insert("format".into(), self.options.format.clone());
        rows.insert("version".into(), "2".into());
        rows.insert("type".into(), "baselayer".into());
        rows.insert("generator".into(), self.options.generator.clone());
        if !self.options.generator_options.is_empty() {
            rows.insert(
                "generator_options".into(),
                self.options.generator_options.clone(),
            );
        }
        if let Some(z) = self.min_zoom {
            rows.insert("minzoom".into(), z.to_string());
        }
        if let Some(z) = self.max_zoom {
            rows.insert("maxzoom".into(), z.to_string());
        }
        if let Some(b) = self.aggregate_bounds {
            rows.insert(
                "bounds".into(),
                format!("{:.6},{:.6},{:.6},{:.6}", b.west, b.south, b.east, b.north),
            );
            let lon = (b.west + b.east) / 2.0;
            let lat = (b.south + b.north) / 2.0;
            let zoom = self.min_zoom.unwrap_or(0);
            rows.insert("center".into(), format!("{lon:.6},{lat:.6},{zoom}"));
        }
        if !self.layer_names.is_empty() {
            // BTreeSet iteration is sorted, matching the C++ std::set order.
            let layers: Vec<String> = self
                .layer_names
                .iter()
                .map(|n| format!(r#"{{"id":"{n}","fields":{{}}}}"#))
                .collect();
            rows.insert(
                "json".into(),
                format!(r#"{{"vector_layers":[{}]}}"#, layers.join(",")),
            );
        }
        // Caller overrides last.
        for (k, v) in &self.options.metadata {
            rows.insert(k.clone(), v.clone());
        }

        self.conn.execute_batch("BEGIN IMMEDIATE TRANSACTION;")?;
        {
            let mut stmt = self
                .conn
                .prepare("INSERT OR REPLACE INTO metadata (name, value) VALUES (?1, ?2);")?;
            for (k, v) in &rows {
                stmt.execute(params![k, v])?;
            }
        }
        self.conn.execute_batch("COMMIT;")?;
        Ok(())
    }

    /// Flush the final transaction and write metadata rows. Idempotent.
    pub fn finish(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        self.commit()?;
        self.write_metadata()?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for MbtilesWriter {
    fn drop(&mut self) {
        // Mirror the C++ destructor: best-effort flush + metadata on drop.
        let _ = self.finish();
    }
}

/// Read-only access to an MBTiles file, for tests and the future tile cache.
pub struct MbtilesReader {
    conn: Connection,
}

impl MbtilesReader {
    /// Open an existing MBTiles file read-only.
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(MbtilesReader { conn })
    }

    /// Fetch the gzipped tile blob for an XYZ coordinate, if present.
    pub fn tile_gz(&self, coordinate: TileCoordinate) -> Result<Option<Vec<u8>>> {
        let tms_y = ((1i64) << coordinate.z) - 1 - coordinate.y as i64;
        let mut stmt = self.conn.prepare(
            "SELECT tile_data FROM tiles WHERE zoom_level=?1 AND tile_column=?2 AND tile_row=?3 LIMIT 1;",
        )?;
        let mut rows = stmt.query(params![coordinate.z, coordinate.x, tms_y])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get::<_, Vec<u8>>(0)?)),
            None => Ok(None),
        }
    }

    /// Number of tile rows in the file.
    pub fn tile_count(&self) -> Result<u64> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM tiles;", [], |r| r.get(0))?;
        Ok(n as u64)
    }

    /// All metadata rows as a sorted map.
    pub fn metadata(&self) -> Result<BTreeMap<String, String>> {
        let mut stmt = self.conn.prepare("SELECT name, value FROM metadata;")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (k, v) = row?;
            out.insert(k, v);
        }
        Ok(out)
    }
}
