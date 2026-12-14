//! CM93 runtime tile server library.
//!
//! Exposes the building blocks (cell index, render context, axum router) so the
//! binary and integration tests share one implementation. The server renders
//! tiles on demand by finding the cells overlapping a requested tile and tiling
//! just that coordinate through the shared `cm93-tile` pipeline.

pub mod app;
pub mod index;
pub mod render;
pub mod style;

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use cm93_decode::{Dictionary, discover_cells, discover_dictionary};
use cm93_tile::{BinningOptions, TileOptions};

use app::AppState;
use index::CellIndex;
use render::{CellCache, RenderContext};

/// Configuration for constructing the server state.
pub struct ServerConfig {
    pub source: std::path::PathBuf,
    pub dictionary_dir: Option<std::path::PathBuf>,
    pub min_zoom: u32,
    pub max_zoom: u32,
    pub cell_cache_capacity: usize,
    pub tile_url_template: String,
}

/// Build shared [`AppState`]: load the dictionary, discover + index cells, and
/// assemble the render context.
pub fn build_state(config: ServerConfig) -> Result<Arc<AppState>> {
    let dict_dir = match &config.dictionary_dir {
        Some(d) => d.clone(),
        None => discover_dictionary(&config.source)
            .context("could not find CM93OBJ.DIC under source; pass --dictionary")?,
    };
    let mut dictionary = Dictionary::default();
    if !dictionary.load(&dict_dir) {
        bail!("failed to load dictionary at {}", dict_dir.display());
    }

    let cells = discover_cells(&config.source);
    if cells.is_empty() {
        bail!("no CM93 cells found under {}", config.source.display());
    }
    let index = CellIndex::build(&cells);

    let options = TileOptions {
        binning: BinningOptions {
            min_zoom: config.min_zoom,
            max_zoom: config.max_zoom,
            max_tiles_per_feature: 4096,
        },
        ..TileOptions::default()
    };

    let ctx = RenderContext {
        index,
        dictionary,
        cell_cache: CellCache::new(config.cell_cache_capacity),
        options,
    };

    Ok(Arc::new(AppState {
        ctx,
        tile_url_template: config.tile_url_template,
        min_zoom: config.min_zoom,
        max_zoom: config.max_zoom,
    }))
}
