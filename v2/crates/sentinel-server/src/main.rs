use std::sync::Arc;

use anyhow::Context;
use secrecy::ExposeSecret;
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, KeySource, load_or_create_key};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_store::{DbConfig, Store};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    // 1. Configuration: every problem is reported at once.
    let config = Config::from_env()?;
    for var in &config.unknown_vars {
        tracing::warn!(%var, "unknown setting in the environment, ignored (a typo?)");
    }

    if std::env::args().nth(1).as_deref() == Some("verify-audit-log") {
        return verify_audit_log(&config).await;
    }

    // 2. The secret key, before anything can need it.
    let (key, source) = load_or_create_key(config.secret_key.as_ref(), &config.secrets_dir)?;
    let keys = Arc::new(KeyRing::new(key));
    match &source {
        KeySource::Env => tracing::info!(key_id = %keys.key_id(), "secret key from SENTINEL_SECRET_KEY"),
        KeySource::File(path) => {
            tracing::info!(key_id = %keys.key_id(), path = %path.display(), "secret key loaded");
        }
        KeySource::Generated(path) => tracing::warn!(
            key_id = %keys.key_id(),
            path = %path.display(),
            "generated a new secret key; back up this file: without it, stored passwords \
             cannot be decrypted"
        ),
    }

    // 3. The database: migrations run before the server listens (#62).
    let db = DbConfig {
        url: config.database_url.expose_secret().to_owned(),
        max_connections: config.database_max_connections,
        wait: config.database_wait,
    };
    let store = Store::connect(&db).await?;
    store.migrate().await?;

    // 4. Settings: refuse a key that does not match the database, then
    //    store first values from the environment.
    let settings = Settings::new(store.clone(), keys);
    settings.check_key().await?;
    settings.apply_seeds(&config.seeds).await?;

    // 5. The web UI, if installed.
    if sentinel_server::web::is_installed(&config.web_dir) {
        tracing::info!(dir = %config.web_dir.display(), "serving the web interface");
    } else {
        tracing::warn!(
            dir = %config.web_dir.display(),
            "no web interface found (index.html missing); serving the API only"
        );
    }
    let state = AppState {
        store,
        settings,
        web_dir: Some(config.web_dir.clone()),
        trusted_proxies: config.trusted_proxies.clone().into(),
    };

    // Loopback by default; a reverse proxy or an explicit address exposes it.
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("binding {}", config.listen))?;
    tracing::info!(addr = %config.listen, version = sentinel_core::VERSION, "sentinel server listening");

    axum::serve(
        listener,
        app(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .context("serving")
}

/// `sentinel-server verify-audit-log`: checks the audit log's hash chain and
/// exits non-zero if it is broken. Prints the newest hash to note down.
async fn verify_audit_log(config: &Config) -> anyhow::Result<()> {
    let db = DbConfig {
        url: config.database_url.expose_secret().to_owned(),
        max_connections: 2,
        wait: config.database_wait,
    };
    let store = Store::connect(&db).await?;
    match store.verify_audit_chain().await? {
        None => {
            match store.audit_chain_head().await? {
                Some(head) => println!(
                    "audit log intact: {} entries, newest hash {}",
                    head.chain_seq, head.hash
                ),
                None => println!("audit log intact: no entries yet"),
            }
            Ok(())
        }
        Some(b) => {
            let why = match b.problem.as_str() {
                "gap" => "an entry is missing",
                "link" => "an entry does not follow the one before it (an earlier entry was rewritten)",
                _ => "the entry was changed after it was written",
            };
            anyhow::bail!("audit log BROKEN at entry {}: {why}", b.chain_seq)
        }
    }
}
