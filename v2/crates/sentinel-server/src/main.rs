mod cli;

use std::sync::Arc;

use anyhow::Context;
use sentinel_server::backups::restore::db_config;
use sentinel_server::backups::{self, Backups};
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, KeySource, load_or_create_key};
use sentinel_server::settings::Settings;
use sentinel_server::{AppState, app};
use sentinel_store::Store;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    sentinel_server::health::mark_start();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if cli::needs_nothing(&args) {
        return Ok(());
    }

    // 1. Configuration: every problem is reported at once.
    let config = Config::from_env()?;
    for var in &config.unknown_vars {
        tracing::warn!(%var, "unknown setting in the environment, ignored (a typo?)");
    }
    if let Some((command, rest)) = args.split_first() {
        return cli::run(&config, command, rest).await;
    }

    match sentinel_probes::room_for_sockets() {
        Ok(files) => tracing::debug!(files, "open files allowed"),
        Err(e) => tracing::warn!(error = %e, "the limit of open files stays as it is"),
    }

    // 2. The database, and the secret key, before anything can need it.
    let store = Store::connect(&db_config(&config, config.database_max_connections)).await?;
    sentinel_server::machine::watch_dir(&config.secrets_dir);
    cli::adopt_keys(&config, &store).await?;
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

    // 3. Migrations run before the server listens (#62).
    let settings = Settings::new(store.clone(), keys);
    let backups = Backups::new(&config, store.clone(), settings.clone())?;
    let backed_up = cli::back_up_before_update(&config, &store, &backups).await?;
    store.migrate().await?;
    if let Some(run) = backed_up {
        backups.record(&run).await?;
    }
    backups.register_key().await?;
    let workers = store.clone();
    tokio::spawn(async move {
        match workers.ensure_worker().await {
            Ok(true) => {}
            Ok(false) => tracing::error!(
                "TimescaleDB's background worker does not run: old measurements are neither compressed nor \
                 removed. Restart the database; if that does not help, raise \
                 timescaledb.max_background_workers"
            ),
            Err(e) => tracing::warn!(error = %e, "looking after TimescaleDB's background worker failed"),
        }
    });

    // 4. Settings: refuse a key that does not match the database, then
    //    store first values from the environment.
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
    probes.collect(
        sentinel_server::scheduler::ProbeKind::Media,
        Arc::new(sentinel_server::media::MediaCollector::new(
            store.clone(),
            settings.key_ring(),
        )),
    );
    probes.collect(
        sentinel_server::scheduler::ProbeKind::Virt,
        Arc::new(sentinel_server::virt::VirtCollector::new(
            store.clone(),
            settings.key_ring(),
        )),
    );
    // "Back up now" works without checks too, as the network tools do.
    sentinel_server::configs::spawn(store.clone(), settings.key_ring(), !config.checks);
    let checks = if config.checks {
        sentinel_server::ingest::spawn_stale_sweep(store.clone(), ingest.clone());
        sentinel_server::triggers::spawn_evaluator(store.clone());
        sentinel_server::connections::spawn(store.clone());
        sentinel_server::maps::spawn(store.clone());
        sentinel_server::outside::route::spawn(store.clone());
        sentinel_server::discovery::spawn(
            sentinel_server::discovery::Scanner::new(store.clone(), settings.key_ring(), snmp.clone(), None)
                .telling(settings.clone(), sentinel_server::mail::Mailer::default()),
        );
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
        sentinel_server::redundancy::spawn(store.clone());
        let outbound = sentinel_notify::Outbound::new(sentinel_probes::names::ExactNames)?;
        sentinel_server::alerts::spawn(
            store.clone(),
            settings.clone(),
            sentinel_server::mail::Mailer::default(),
            outbound.clone(),
        );
        sentinel_server::tickets::work::spawn(store.clone(), settings.clone(), outbound.clone());
        sentinel_server::webhooks::spawn(store.clone(), settings.clone(), outbound.clone());
        sentinel_server::reports::spawn(
            store.clone(),
            settings.clone(),
            sentinel_server::mail::Mailer::default(),
        );
        sentinel_server::heartbeat::spawn(settings.clone(), s.clone(), outbound.clone());
        sentinel_server::updates::spawn(settings.clone(), outbound);
        sentinel_server::health::spawn_sampler(store.clone(), s.clone(), push.ingest.clone());
    }
    sentinel_server::directory::sync::spawn(accounts.directory().clone());
    sentinel_server::versions::spawn(store.clone());
    let desk = backups::desk::Desk::new(backups.clone(), Arc::new(config.clone()));
    if config.checks {
        backups::copies::spawn(backups.clone());
        backups::spawn(backups);
    }
    let watched = store.clone();
    let live = sentinel_server::live::Live::default();
    live.listen(&store);
    sentinel_store::tool_runs::interrupted(&mut *store.pool().acquire().await?).await?;
    // Ten-second numbers for maps that somebody looks at.
    let fast = checks
        .is_some()
        .then(|| sentinel_server::maps::fast::Fast::new(store.clone(), settings.clone(), snmp.clone()));
    let calls = push.calls.clone();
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
        tools: sentinel_server::tools::Tools::default(),
    };

    // Loopback by default; a reverse proxy or an explicit address exposes it.
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("binding {}", config.listen))?;
    tracing::info!(addr = %config.listen, version = sentinel_core::VERSION, "sentinel server listening");

    let mut app = app(state).layer(axum::Extension(desk));
    if let Some(fast) = fast {
        app = app.layer(axum::Extension(fast));
    }
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        tokio::select! {
            () = stop_requested() => {}
            () = watched.replaced() => {
                // Docker or systemd starts it again. Everything it knows is
                // from the database that is gone, so it does not wait long.
                tracing::warn!("a restore replaced the database; stopping, to start anew with it");
                tokio::spawn(async {
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    std::process::exit(0);
                });
                // In a container the restore command ends with the server:
                // let it say that it is done.
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }
        // Open streams and waiting agents would keep the server from stopping.
        calls.close();
        live.send(sentinel_server::live::Change::Closing);
    })
    .await
    .context("serving")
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
