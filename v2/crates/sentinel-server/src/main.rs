use std::sync::Arc;

use anyhow::Context;
use secrecy::ExposeSecret as _;
use sentinel_backup::file::{Contents, Reason};
use sentinel_backup::key::BackupKey;
use sentinel_backup::shelf::Shelf;
use sentinel_server::backups::restore::{self, db_config};
use sentinel_server::backups::{self, Backups};
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, KeySource, load_or_create_key};
use sentinel_server::settings::{BACKUP_KEY_ID_SETTING, KEY_ID_SETTING, Settings};
use sentinel_server::{AppState, app};
use sentinel_store::Store;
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
        Some("backup") => return backup(&config, &args[1..]).await,
        Some("backups") => return list_backups(&config).await,
        Some("backup-key") => return backup_key(&config),
        Some("restore") => return restore_command(&config, &args[1..]).await,
        Some("compare-v1") => return compare_v1(&config, &args[1..]).await,
        Some(other) => anyhow::bail!(
            "unknown command {other:?}; commands: verify-audit-log, load-breached-passwords FILE, \
             setup-code, healthcheck, backup [--settings-only], backups, backup-key, restore, compare-v1 [DAYS]"
        ),
        None => {}
    }

    // 2. The database, and the secret key, before anything can need it.
    let store = Store::connect(&db_config(&config, config.database_max_connections)).await?;
    sentinel_server::machine::watch_dir(&config.secrets_dir);
    adopt_keys(&config, &store).await?;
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
    let backed_up = back_up_before_update(&config, &store, &backups).await?;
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
        sentinel_server::heartbeat::spawn(settings.clone(), s.clone(), outbound.clone());
        sentinel_server::updates::spawn(settings.clone(), outbound);
        sentinel_server::health::spawn_sampler(store.clone(), s.clone(), push.ingest.clone());
    }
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

/// A new version is about to change the database, which an older one cannot
/// use afterwards: back it up first. Without a place for backups the update
/// goes on, as before there were any; when the backup itself fails, it does
/// not.
async fn back_up_before_update(
    config: &Config,
    store: &Store,
    backups: &Backups,
) -> anyhow::Result<Option<sentinel_store::backups::Run>> {
    if !config.backup_before_update || !store.needs_migration().await? {
        return Ok(None);
    }
    if let Err(e) = backups.check_place() {
        tracing::warn!(error = %e, "no backup before this update");
        return Ok(None);
    }
    let schema = store.schema_version().await?.unwrap_or_default();
    if backups::update::is_backed_up(backups, schema) {
        tracing::info!("this version changes the database; it was backed up for this update");
        return Ok(None);
    }
    tracing::info!("this version changes the database; backing it up first");
    let run = backups.before_update().await.context(
        "the backup before the update failed, so the database was left as it was. Fix the cause, go back \
         to the version before, or set SENTINEL_BACKUP_BEFORE_UPDATE=off to update without a backup",
    )?;
    Ok(Some(run))
}

/// After a restore the database belongs to other keys than the ones in use;
/// they lie ready beside them.
async fn adopt_keys(config: &Config, store: &Store) -> anyhow::Result<()> {
    if store.schema_version().await?.is_none() {
        return Ok(());
    }
    let text = |v: Option<serde_json::Value>| v.and_then(|v| v.as_str().map(str::to_owned));
    let secret = text(store.setting(KEY_ID_SETTING).await?);
    let backup = text(store.setting(BACKUP_KEY_ID_SETTING).await?);
    if sentinel_server::secrets::adopt(&config.secrets_dir, secret.as_deref(), backup.as_deref())? {
        tracing::info!("now using the keys that belong to the restored database");
    }
    Ok(())
}

async fn backups_for_command(config: &Config) -> anyhow::Result<(Store, Backups)> {
    let store = connect_for_command(config).await?;
    adopt_keys(config, &store).await?;
    let (key, _) = load_or_create_key(config.secret_key.as_ref(), &config.secrets_dir)?;
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(key)));
    let backups = Backups::new(config, store.clone(), settings)?;
    Ok((store, backups))
}

/// `sentinel-server backup [--settings-only]`: makes a backup now.
async fn backup(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let (store, backups) = backups_for_command(config).await?;
    let contents = match args {
        [] => backups.contents().await?,
        [a] if a == "--settings-only" => Contents::Settings,
        [a] if a == "--full" => Contents::Full,
        _ => anyhow::bail!("usage: sentinel-server backup [--full | --settings-only]"),
    };
    let made = backups.run(Reason::Manual, contents, "").await?;
    backups::audit_command(&store, &made).await?;
    println!("Backup made: {} ({})", made.name, size(made.bytes));
    println!("In {}", backups.shelf().dir().display());
    Ok(())
}

/// `sentinel-server backups`: lists them.
async fn list_backups(config: &Config) -> anyhow::Result<()> {
    let shelf = Shelf::new(&config.backup_dir);
    let all = shelf.list()?;
    if all.is_empty() {
        println!("There are no backups in {}.", shelf.dir().display());
    }
    for b in all {
        let what = match &b.header {
            Some(h) => format!(
                "{}, Sentinel {}, database {}",
                h.contents.word(),
                h.sentinel,
                h.schema
            ),
            None => "cannot be read".to_owned(),
        };
        println!("{}  {:>10}  {what}", b.name, size(b.bytes));
    }
    Ok(())
}

/// `sentinel-server backup-key`: shows the key, for the person who keeps it.
/// The web interface never does.
fn backup_key(config: &Config) -> anyhow::Result<()> {
    let key =
        sentinel_server::secrets::load_or_create_backup_key(config.backup_key.as_ref(), &config.secrets_dir)?;
    println!("Backup key: {}", key.to_text().as_str());
    println!("Keep it away from this server, such as in a password manager. A backup opens only with it.");
    Ok(())
}

/// `sentinel-server restore [--yes] BACKUP`, `restore --undo`.
async fn restore_command(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (which, sure) = match args[..] {
        ["--undo"] => {
            restore::undo(config).await?;
            println!("Back to the database from before the restore. Sentinel starts again with it.");
            return Ok(());
        }
        ["--yes", which] | [which, "--yes"] => (which, true),
        [which] if !which.starts_with("--") => (which, false),
        _ => anyhow::bail!(
            "usage: sentinel-server restore [--yes] BACKUP (a name from `backups`, or a path), or \
             sentinel-server restore --undo"
        ),
    };
    let file = Shelf::new(&config.backup_dir)
        .path(which)
        .unwrap_or_else(|| which.into());
    let header = restore::look(&file)?;
    let made = jiff::Timestamp::from_second(header.created_at)?;
    println!(
        "Backup of {made}: {}, Sentinel {}",
        header.contents.word(),
        header.sentinel
    );
    if header.contents == Contents::Settings {
        println!("It holds no problems and no measurements.");
    }
    if !sure {
        let answer = ask("It replaces everything in this Sentinel. Type yes to go on: ")?;
        anyhow::ensure!(answer.eq_ignore_ascii_case("yes"), "nothing was changed");
    }
    let key = match restore::known_key(config, &header)? {
        Some(k) => k,
        None => {
            println!("It was made with another backup key than this server's.");
            BackupKey::parse(&ask("Backup key: ")?)?
        }
    };
    println!("Restoring. This can take a while.");
    let done = restore::restore(config, &file, key, "").await?;
    println!(
        "Restored: {} hosts, {} people. Sentinel starts again with it.",
        done.hosts, done.people
    );
    if done.audit_log_broken {
        println!("The audit log in the backup is broken; see: sentinel-server verify-audit-log");
    }
    println!("The database from before is kept for a week. To go back to it: sentinel-server restore --undo");
    Ok(())
}

fn ask(question: &str) -> anyhow::Result<zeroize::Zeroizing<String>> {
    use std::io::Write;
    print!("{question}");
    std::io::stdout().flush()?;
    let mut answer = zeroize::Zeroizing::new(String::new());
    std::io::stdin().read_line(&mut answer)?;
    let trimmed = answer.trim().to_owned();
    Ok(zeroize::Zeroizing::new(trimmed))
}

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 1000.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{:.1} GB", mb / 1000.0)
    }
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
    Ok(Store::connect(&db_config(config, 2)).await?)
}

/// `sentinel-server compare-v1 [DAYS]`: what Sentinel 1 and this server say
/// of the same devices, and where they differ. Changes nothing.
async fn compare_v1(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let days = match args {
        [] => 7,
        [days] => days
            .parse()
            .ok()
            .filter(|d| (1..=365).contains(d))
            .context("how many days to compare: a number from 1 to 365")?,
        _ => anyhow::bail!("usage: sentinel-server compare-v1 [DAYS]"),
    };
    let v1 = config
        .v1_database_url
        .as_ref()
        .context("set SENTINEL_V1_DATABASE_URL to the address of Sentinel 1's database")?;
    let store = connect_for_command(config).await?;
    let mut conn = store.pool().acquire().await?;
    let report = sentinel_server::compare_v1::compare(v1.expose_secret(), &mut conn, days).await?;
    print!("{report}");
    Ok(())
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
