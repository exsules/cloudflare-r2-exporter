#![forbid(unsafe_code)]

mod api;
mod collect;
mod config;
mod metrics;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use axum::{
    Router,
    http::{StatusCode, header},
    response::Html,
    routing::get,
};
use clap::Parser;
use collect::{Dataset, Snapshot};
use config::{Config, Format};
use tokio::{net::TcpListener, signal, sync::watch};

type Cache = [watch::Receiver<Snapshot>; 3];

fn router(cache: Cache) -> Router {
    let ready = cache.clone();
    let home = concat!(
        "<!doctype html><html lang=en><meta charset=utf-8><title>Cloudflare R2 exporter</title>",
        "<h1>Cloudflare R2 exporter</h1><a href='/metrics'>Metrics</a> · ",
        "<a href='",
        env!("CARGO_PKG_REPOSITORY"),
        "'>Documentation</a></html>"
    );
    Router::new()
        .route("/", get(move || async move { Html(home) }))
        .route("/healthz", get(|| async { StatusCode::OK }))
        .route(
            "/readyz",
            get(move || async move {
                if ready
                    .iter()
                    .any(|rx| rx.borrow().stats.last_success.is_some())
                {
                    StatusCode::OK
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                }
            }),
        )
        .route(
            "/metrics",
            get(move || async move {
                let snapshots = cache.map(|rx| rx.borrow().clone());
                (
                    [(
                        header::CONTENT_TYPE,
                        "text/plain; version=0.0.4; charset=utf-8",
                    )],
                    metrics::expose(snapshots),
                )
            }),
        )
}

async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term =
            signal::unix::signal(signal::unix::SignalKind::terminate()).expect("register SIGTERM");
        tokio::select! { _=signal::ctrl_c()=>(), _=term.recv()=>() }
    }
    #[cfg(not(unix))]
    {
        let _ = signal::ctrl_c().await;
    }
    tracing::info!("shutting down");
}

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<()> {
    let config = Config::parse();
    let filter = tracing_subscriber::filter::Targets::new()
        .with_target(env!("CARGO_CRATE_NAME"), config.log_level);
    use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
    let subscriber = tracing_subscriber::registry().with(filter);
    match config.log_format {
        Format::Text => subscriber.with(tracing_subscriber::fmt::layer()).init(),
        Format::Json => subscriber
            .with(tracing_subscriber::fmt::layer().json())
            .init(),
    }
    let api = api::Client::new(&config)?;
    let listener = TcpListener::bind(config.listen_address)
        .await
        .context("cannot bind listen address")?;
    tracing::info!(address=%listener.local_addr()?,"listening");
    let channels = Dataset::ALL.map(|_| watch::channel(Snapshot::default()));
    let cache = channels.each_ref().map(|(_, rx)| rx.clone());
    let mut tasks = tokio::task::JoinSet::new();
    let config = std::sync::Arc::new(config);
    for (dataset, (tx, _)) in Dataset::ALL.into_iter().zip(channels) {
        tasks.spawn(collect::run(dataset, api.clone(), config.clone(), tx));
    }
    tokio::select! {
        result=axum::serve(listener,router(cache)).with_graceful_shutdown(shutdown())=>result?,
        _=tasks.join_next()=>anyhow::bail!("collector exited unexpectedly"),
    }
    tasks.shutdown().await;
    Ok(())
}
