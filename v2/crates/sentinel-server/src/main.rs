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
    sentinel_server::health::mark_start();

    // 1. Configuration: every problem is reported at once.
    let config = Config::from_env()?;
    for var in &config.unknown_vars {
        tracing::warn!(%var, "unknown setting in the environment, ignored (a typo?)");
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("verify-audit-log") => return verify_audit_log(&config).await,
        Some("load-breached-passwords") => {
            return load_breached_passwords(&config, args.get(1).map(String::as_str)).await;
        }
        Some("setup-code") => return setup_code(&config).await,
        Some("healthcheck") => return healthcheck(&config).await,
        Some(other) => anyhow::bail!(
            "unknown command {other:?}; commands: verify-audit-log, load-breached-passwords FILE, \
             setup-code, healthcheck"
        ),
        None => {}
    }

    // 2. The secret key, before anything can need it.
    sentinel_server::machine::watch_dir(&config.secrets_dir);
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
        password: config
            .database_password
            .as_ref()
            .map(|p| p.expose_secret().to_owned()),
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
    let accounts = sentinel_server::accounts::Accounts::new(store.clone(), settings.clone());
    // A new server: print the code /setup asks for.
    if let Some(code) = sentinel_server::setup::Setup::new(store.clone())
        .new_code()
        .await?
    {
        tracing::warn!(
            setup_code = %code,
            "no accounts yet: open /setup in a browser and enter this setup code to create the \
             first admin"
        );
    }
    // Expired and revoked sessions, passkey challenges and email links are
    // removed every hour, and the retention settings are applied (at start
    // too: the first tick is immediate).
    let purge_store = store.clone();
    let purge_settings = settings.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            every.tick().await;
            match sentinel_server::retention::apply(&purge_store, &purge_settings).await {
                Ok(changed) => {
                    for (table, days) in changed {
                        tracing::info!(table, days, "retention policy set");
                    }
                }
                Err(e) => tracing::warn!(error = %e, "applying retention settings failed"),
            }
            match purge_store.purge_sessions().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(sessions = n, "removed ended sessions"),
                Err(e) => tracing::warn!(error = %e, "removing ended sessions failed"),
            }
        }
    });
    // Check results: the ingest pipeline (batches metrics, runs the state
    // engine, opens and closes problems), the sweep that marks quiet
    // checks UNKNOWN, and the scheduler that runs checks and feeds ingest.
    // Probes: ICMP and TCP (D5), HTTP and TLS (D6), DNS and domain expiry
    // (D7); push pings (D8) go straight to ingest.
    let ingest = sentinel_server::ingest::Ingest::start(
        store.clone(),
        sentinel_server::ingest::IngestConfig::default(),
    );
    let push = sentinel_server::push::PushIntake::new(ingest.clone());
    sentinel_server::devices::profiles::reload(&store).await?;
    let snmp = sentinel_snmp::Snmp::default();
    let mut probes = sentinel_server::probes::all(settings.key_ring());
    probes.collect(
        sentinel_server::scheduler::ProbeKind::Snmp,
        Arc::new(sentinel_server::devices::SnmpCollector::new(
            store.clone(),
            settings.key_ring(),
            snmp.clone(),
        )),
    );
    let checks = if config.checks {
        sentinel_server::ingest::spawn_stale_sweep(store.clone());
        sentinel_server::triggers::spawn_evaluator(store.clone());
        Some(sentinel_server::scheduler::Scheduler::start(
            store.clone(),
            settings.clone(),
            ingest,
            probes,
            sentinel_server::scheduler::SchedulerConfig::default(),
        ))
    } else {
        tracing::warn!(
            "SENTINEL_CHECKS is off: no checks or triggers run, and only push pings change states"
        );
        None
    };
    if let Some(s) = &checks {
        sentinel_server::downtime::spawn(store.clone(), s.clone());
        let outbound = sentinel_notify::Outbound::new(sentinel_probes::names::ExactNames)?;
        sentinel_server::alerts::spawn(
            store.clone(),
            settings.clone(),
            sentinel_server::mail::Mailer::default(),
            outbound.clone(),
        );
        sentinel_server::tickets::work::spawn(store.clone(), settings.clone(), outbound.clone());
        sentinel_server::webhooks::spawn(store.clone(), settings.clone(), outbound.clone());
        sentinel_server::heartbeat::spawn(settings.clone(), s.clone(), outbound);
        sentinel_server::health::spawn_sampler(store.clone(), s.clone(), push.ingest.clone());
    }
    sentinel_server::versions::spawn(store.clone());
    let live = sentinel_server::live::Live::default();
    live.listen(&store);
    let state = AppState {
        accounts,
        store,
        settings,
        web_dir: Some(config.web_dir.clone()),
        trusted_proxies: config.trusted_proxies.clone().into(),
        checks,
        push,
        live: live.clone(),
        snmp,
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
    .with_graceful_shutdown(async move {
        stop_requested().await;
        // Open streams would keep the server from stopping.
        live.send(sentinel_server::live::Change::Closing);
    })
    .await
    .context("serving")
}

/// `sentinel-server setup-code`: prints a fresh code for first-run setup
/// (replacing the one in the log), while no account exists.
async fn setup_code(config: &Config) -> anyhow::Result<()> {
    let store = connect_for_command(config).await?;
    store.migrate().await?;
    match sentinel_server::setup::Setup::new(store).new_code().await? {
        Some(code) => println!("Setup code: {code}"),
        None => println!("This Sentinel is already set up; there is no setup code."),
    }
    Ok(())
}

/// `sentinel-server load-breached-passwords FILE`: loads SHA-1 hashes (one
/// per line, `HASH` or `HASH:count`; `-` reads standard input) into the
/// offline breached-password list.
async fn load_breached_passwords(config: &Config, file: Option<&str>) -> anyhow::Result<()> {
    let Some(file) = file else {
        anyhow::bail!("usage: sentinel-server load-breached-passwords FILE (or - for standard input)");
    };
    let reader: Box<dyn std::io::BufRead> = if file == "-" {
        Box::new(std::io::stdin().lock())
    } else {
        let f = std::fs::File::open(file).with_context(|| format!("opening {file}"))?;
        Box::new(std::io::BufReader::new(f))
    };
    let store = connect_for_command(config).await?;
    store.migrate().await?;
    let actor = sentinel_store::audit::Actor::system("load-breached-passwords");
    let (read, added, skipped) =
        sentinel_server::accounts::load_breached_list(&store, reader, &actor).await?;
    println!(
        "read {read} lines: {added} new hashes, {skipped} lines skipped (not a SHA-1 hash); \
         the list now holds {} hashes",
        store.breached_offline_count().await?
    );
    Ok(())
}

async fn connect_for_command(config: &Config) -> anyhow::Result<Store> {
    let db = DbConfig {
        url: config.database_url.expose_secret().to_owned(),
        password: config
            .database_password
            .as_ref()
            .map(|p| p.expose_secret().to_owned()),
        max_connections: 2,
        wait: config.database_wait,
    };
    Ok(Store::connect(&db).await?)
}

/// `sentinel-server verify-audit-log`: checks the audit log's hash chain and
/// exits non-zero if it is broken. Prints the newest hash to note down.
async fn verify_audit_log(config: &Config) -> anyhow::Result<()> {
    let store = connect_for_command(config).await?;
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

/// `sentinel-server healthcheck`: asks the running server's `/health`
/// (for the container health check; the image has no curl). Exits
/// non-zero unless it answers 200 within 5 s.
async fn healthcheck(config: &Config) -> anyhow::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut addr = config.listen;
    if addr.ip().is_unspecified() {
        addr.set_ip(if addr.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        });
    }
    let ask = async {
        let mut s = tokio::net::TcpStream::connect(addr).await?;
        s.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")
            .await?;
        let mut head = [0_u8; 64];
        let n = s.read(&mut head).await?;
        anyhow::Ok(String::from_utf8_lossy(&head[..n]).into_owned())
    };
    let head = tokio::time::timeout(std::time::Duration::from_secs(5), ask)
        .await
        .context("no answer within 5 s")??;
    let status = head.lines().next().unwrap_or_default();
    anyhow::ensure!(
        status.split_whitespace().nth(1) == Some("200"),
        "unhealthy: {status}"
    );
    println!("healthy");
    Ok(())
}

/// Ctrl C, or SIGTERM from systemd and Docker.
async fn stop_requested() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = interrupt => {}
            _ = term.recv() => {}
        }
        return;
    }
    let _ = interrupt.await;
}
