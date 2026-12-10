use anyhow::Context;
use sentinel_store::{DbConfig, Store};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    // The database comes first: migrations run before the server listens
    // (#62), so nothing is ever served from an old schema.
    let url = std::env::var("SENTINEL_DATABASE_URL").context(
        "SENTINEL_DATABASE_URL is not set; it must point at PostgreSQL 16 with TimescaleDB, \
         for example postgres://sentinel:PASSWORD@db:5432/sentinel",
    )?;
    let db = DbConfig::new(url);
    let store = Store::connect(&db).await?;
    store.migrate().await?;
    let _store = store; // Handed to the API in task A3.

    // Loopback by default; a reverse proxy or an explicit address exposes it.
    let addr = std::env::var("SENTINEL_LISTEN").unwrap_or_else(|_| "127.0.0.1:3101".to_owned());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("binding {addr}"))?;
    tracing::info!(%addr, version = sentinel_core::VERSION, "sentinel server listening");

    axum::serve(listener, sentinel_server::router())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .context("serving")
}
