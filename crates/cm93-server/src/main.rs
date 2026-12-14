//! `cm93-server` binary: serve CM93 vector tiles over HTTP.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;

use cm93_server::{ServerConfig, build_state};

#[derive(Parser)]
#[command(
    name = "cm93-server",
    version,
    about = "CM93 runtime vector tile server"
)]
struct Cli {
    /// CM93 dataset directory (or a single cell file).
    source: PathBuf,
    /// Explicit dictionary directory (else auto-discovered).
    #[arg(long)]
    dictionary: Option<PathBuf>,
    /// Listen address.
    #[arg(long, default_value = "0.0.0.0:8080")]
    listen: String,
    /// Minimum zoom served.
    #[arg(long, default_value_t = 0)]
    min_zoom: u32,
    /// Maximum zoom served.
    #[arg(long, default_value_t = 16)]
    max_zoom: u32,
    /// Number of cells to keep decoded in memory.
    #[arg(long, default_value_t = 256)]
    cell_cache: usize,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let addr: SocketAddr = cli.listen.parse().context("invalid --listen address")?;

    let tile_url_template = format!("http://{addr}/tiles/{{z}}/{{x}}/{{y}}.pbf");
    let state = build_state(ServerConfig {
        source: cli.source,
        dictionary_dir: cli.dictionary,
        min_zoom: cli.min_zoom,
        max_zoom: cli.max_zoom,
        cell_cache_capacity: cli.cell_cache,
        tile_url_template,
    })?;

    eprintln!(
        "indexed {} cells; listening on http://{addr}",
        state.ctx.index.len()
    );
    let app = cm93_server::app::build_router(state);

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .context("bind listener")?;
    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
