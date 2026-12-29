//! `cm93-charts-server` binary: serve CM93 vector tiles over HTTP.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;

use cm93_charts_server::index::DETAIL_MAX;
use cm93_charts_server::{ServerConfig, build_state};

#[derive(Parser)]
#[command(
    name = "cm93-charts-server",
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
    /// Show finer charts sooner (up to 5) or later (down to -5), like the CM93
    /// detail slider in OpenCPN.
    #[arg(
        long,
        default_value_t = 0,
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(i32).range(-(DETAIL_MAX as i64)..=DETAIL_MAX as i64)
    )]
    detail: i32,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let addr: SocketAddr = cli.listen.parse().context("invalid --listen address")?;

    let base_url = format!("http://{addr}");
    let state = build_state(ServerConfig {
        source: cli.source,
        dictionary_dir: cli.dictionary,
        min_zoom: cli.min_zoom,
        max_zoom: cli.max_zoom,
        cell_cache_capacity: cli.cell_cache,
        detail: cli.detail,
        base_url,
    })?;

    eprintln!(
        "indexed {} cells; listening on http://{addr}",
        state.ctx.index.len()
    );
    let app = cm93_charts_server::app::build_router(state);

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .context("bind listener")?;
    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
