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
    pub detail: i32,
    pub base_url: String,
}

/// Build shared [`AppState`]: load the dictionary, discover + index cells, and
/// assemble the render context.
pub fn build_state(config: ServerConfig) -> Result<Arc<AppState>> {
    // Otherwise a mistyped or unreadable path is reported as a missing dictionary.
    let source = &config.source;
    if source.is_file() {
        std::fs::File::open(source).map(drop)
    } else {
        std::fs::read_dir(source).map(drop)
    }
    .with_context(|| format!("cannot read the charts at {}", source.display()))?;

    let dict_dir = match &config.dictionary_dir {
        Some(d) => d.clone(),
        None => discover_dictionary(&config.source).with_context(|| {
            format!(
                "no CM93OBJ.DIC in or below {}; pass --dictionary",
                source.display()
            )
        })?,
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

    let ctx = RenderContext {
        index,
        dictionary,
        cell_cache: CellCache::new(config.cell_cache_capacity),
        detail: config.detail,
    };

    Ok(Arc::new(AppState {
        ctx,
        base_url: config.base_url,
        min_zoom: config.min_zoom,
        max_zoom: config.max_zoom,
    }))
}
