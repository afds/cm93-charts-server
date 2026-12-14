//! `cm93` command-line tiler.
//!
//! A subset of the C++ CLI (`src/main.cpp`): the `tile` and `inspect`
//! subcommands, wiring decode → normalize → tile → MBTiles. The `--dictionary`
//! is discovered automatically when not given.

mod discover;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use cm93_decode::{CellLoad, Dictionary, load_cell};
use cm93_mbtiles::{MbtilesOptions, MbtilesWriter};
use cm93_normalize::{FeatureNormalizer, GeometryType};
use cm93_tile::{BinningOptions, TileOptions, tile_features};

use discover::{discover_cells, discover_dictionary};

#[derive(Parser)]
#[command(name = "cm93", version, about = "CM93 vector chart tiler")]
struct Cli {
    /// Explicit CM93 dictionary directory (else auto-discovered from source).
    #[arg(long, global = true)]
    dictionary: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render a CM93 dataset to an MBTiles bundle.
    Tile(TileArgs),
    /// Summarize a CM93 dataset's feature classes without producing tiles.
    Inspect(InspectArgs),
}

#[derive(Args)]
struct TileArgs {
    /// CM93 dataset directory or single cell file.
    source: PathBuf,
    /// Output MBTiles path.
    #[arg(long)]
    mbtiles: PathBuf,
    /// Zoom range, e.g. "8-12" or a single "10".
    #[arg(long, default_value = "6-14")]
    zoom: String,
    /// Tile grid extent.
    #[arg(long, default_value_t = 4096)]
    tile_extent: u32,
    /// Per-feature tile guardrail.
    #[arg(long, default_value_t = 4096)]
    max_tiles_per_feature: usize,
}

#[derive(Args)]
struct InspectArgs {
    /// CM93 dataset directory or single cell file.
    source: PathBuf,
    /// Output format.
    #[arg(long, default_value = "text")]
    format: String,
}

fn parse_zoom(s: &str) -> Result<(u32, u32)> {
    if let Some((a, b)) = s.split_once('-') {
        let lo: u32 = a.trim().parse().context("invalid min zoom")?;
        let hi: u32 = b.trim().parse().context("invalid max zoom")?;
        Ok((lo, hi))
    } else {
        let z: u32 = s.trim().parse().context("invalid zoom")?;
        Ok((z, z))
    }
}

fn load_dictionary(explicit: &Option<PathBuf>, source: &std::path::Path) -> Result<Dictionary> {
    let dir = match explicit {
        Some(d) => d.clone(),
        None => discover_dictionary(source)
            .context("could not find CM93OBJ.DIC under source; pass --dictionary")?,
    };
    let mut dict = Dictionary::default();
    if !dict.load(&dir) {
        bail!("failed to load dictionary at {}", dir.display());
    }
    Ok(dict)
}

fn run_tile(dictionary: &Option<PathBuf>, args: &TileArgs) -> Result<()> {
    let (min_zoom, max_zoom) = parse_zoom(&args.zoom)?;
    let dict = load_dictionary(dictionary, &args.source)?;
    let cells = discover_cells(&args.source);
    if cells.is_empty() {
        bail!("no CM93 cells found under {}", args.source.display());
    }

    let quant = cm93_tile::QuantizationOptions {
        extent: args.tile_extent,
        ..Default::default()
    };
    let options = TileOptions {
        binning: BinningOptions {
            min_zoom,
            max_zoom,
            max_tiles_per_feature: args.max_tiles_per_feature,
        },
        encoding: cm93_tile::GeometryEncodingOptions {
            quantization: quant,
            ..Default::default()
        },
        emit_empty_tiles: false,
    };

    let mut writer = MbtilesWriter::create(MbtilesOptions {
        output_path: args.mbtiles.clone(),
        generator_options: format!("zoom={min_zoom}-{max_zoom}"),
        ..MbtilesOptions::default()
    })
    .context("create MBTiles")?;

    let normalizer = FeatureNormalizer::new();
    let (mut cells_ok, mut cells_failed, mut tiles_total) = (0u64, 0u64, 0u64);

    // Ingest-cell → emit-tiles order. Overlapping cells last-write-wins, exactly
    // as INSERT OR REPLACE in the C++ sink.
    for cell_path in &cells {
        let cell = match load_cell(cell_path) {
            Ok(CellLoad::Complete(c)) | Ok(CellLoad::Truncated { cell: c, .. }) => c,
            Err(_) => {
                cells_failed += 1;
                continue;
            }
        };
        cells_ok += 1;

        let normalized = normalizer.normalize(&cell, &dict);
        let (tiles, _warnings) = tile_features(&normalized.features, &options);
        for rendered in &tiles {
            let layer_names: Vec<&str> = rendered
                .tile
                .layers
                .iter()
                .map(|l| l.name.as_str())
                .collect();
            writer.record_layers(layer_names);
            writer.put_tile(rendered.coordinate, &rendered.tile.to_bytes())?;
            tiles_total += 1;
        }
    }

    writer.finish().context("finish MBTiles")?;

    eprintln!("Processed cells: {cells_ok} (failed {cells_failed})");
    eprintln!("Tiles written:  {tiles_total}");
    Ok(())
}

#[derive(Default)]
struct ClassStats {
    name: String,
    object_type: u8,
    feature_count: u64,
    point_count: u64,
    line_count: u64,
    polygon_count: u64,
    point3d_count: u64,
    empty_count: u64,
}

fn run_inspect(dictionary: &Option<PathBuf>, args: &InspectArgs) -> Result<()> {
    if args.format != "text" && args.format != "json" {
        bail!("invalid --format: {} (expected text or json)", args.format);
    }
    let dict = load_dictionary(dictionary, &args.source)?;
    let cells = discover_cells(&args.source);

    let normalizer = FeatureNormalizer::new();
    let (mut cells_loaded, mut cells_failed, mut feature_total) = (0u64, 0u64, 0u64);
    let mut by_class: BTreeMap<u8, ClassStats> = BTreeMap::new();

    for cell_path in &cells {
        let cell = match load_cell(cell_path) {
            Ok(CellLoad::Complete(c)) | Ok(CellLoad::Truncated { cell: c, .. }) => c,
            Err(_) => {
                cells_failed += 1;
                continue;
            }
        };
        cells_loaded += 1;
        let result = normalizer.normalize(&cell, &dict);
        feature_total += result.features.len() as u64;
        for feature in &result.features {
            let stats = by_class.entry(feature.object_type).or_default();
            stats.object_type = feature.object_type;
            if stats.name.is_empty() {
                stats.name = if !feature.class_name.is_empty() {
                    feature.class_name.clone()
                } else {
                    format!("class_{}", feature.object_type as i32)
                };
            }
            stats.feature_count += 1;
            match feature.geometry_type() {
                GeometryType::Point => stats.point_count += 1,
                GeometryType::LineString => stats.line_count += 1,
                GeometryType::Polygon => stats.polygon_count += 1,
                GeometryType::Point3D => stats.point3d_count += 1,
                _ => stats.empty_count += 1,
            }
        }
    }

    let mut sorted: Vec<&ClassStats> = by_class.values().collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.feature_count));

    if args.format == "json" {
        println!("{{");
        println!("  \"cells_loaded\": {cells_loaded},");
        println!("  \"cells_failed\": {cells_failed},");
        println!("  \"feature_total\": {feature_total},");
        println!("  \"classes\": [");
        for (i, s) in sorted.iter().enumerate() {
            let comma = if i + 1 < sorted.len() { "," } else { "" };
            println!(
                "    {{\"name\":\"{}\",\"object_type\":{},\"count\":{},\"points\":{},\"lines\":{},\"polygons\":{},\"points_3d\":{},\"empty\":{}}}{comma}",
                s.name,
                s.object_type as i32,
                s.feature_count,
                s.point_count,
                s.line_count,
                s.polygon_count,
                s.point3d_count,
                s.empty_count
            );
        }
        println!("  ]");
        println!("}}");
    } else {
        println!("CM93 dataset summary");
        println!("  Cells loaded:   {cells_loaded}");
        if cells_failed > 0 {
            println!("  Cells failed:   {cells_failed}");
        }
        println!("  Total features: {feature_total}");
        println!("\nFeature classes (sorted by frequency):");
        for s in &sorted {
            println!(
                "  {:<12} type={:<4} count={:<8} pt={} ln={} poly={} 3d={} empty={}",
                s.name,
                s.object_type as i32,
                s.feature_count,
                s.point_count,
                s.line_count,
                s.polygon_count,
                s.point3d_count,
                s.empty_count
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match &cli.command {
        Command::Tile(args) => run_tile(&cli.dictionary, args),
        Command::Inspect(args) => run_inspect(&cli.dictionary, args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
