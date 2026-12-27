//! The commands of the `sentinel` program. In the image it is there under two
//! names: `sentinel`, for people, and `sentinel-server`, which older
//! instructions use. Developer notes: `v2/docs/dev/command-line.md`;
//! user-facing: `v2/help/command-line.md`.

use std::sync::Arc;

use anyhow::Context;
use secrecy::ExposeSecret as _;
use sentinel_backup::file::{Contents, Reason};
use sentinel_backup::key::BackupKey;
use sentinel_backup::shelf::Shelf;
use sentinel_server::backups::restore::{self, db_config};
use sentinel_server::backups::{self, Backups};
use sentinel_server::command;
use sentinel_server::config::Config;
use sentinel_server::secrets::{KeyRing, load_or_create_key};
use sentinel_server::settings::{BACKUP_KEY_ID_SETTING, KEY_ID_SETTING, Settings};
use sentinel_store::Store;

const HELP: &str = "\
Usage: sentinel COMMAND

Hosts
  export [FILE]              hosts as a CSV file, or on the screen
  import FILE [--yes]        add the hosts of a CSV file (- reads standard input)

People
  reset-user NAME            a new password for somebody who cannot sign in
      --second-step          also forget their authenticator app and passkeys
      --only-second-step     only that; the password stays
      --turn-on              also turn the account on again
  setup-code                 a new code for the first account
  load-breached-passwords FILE

Backups
  backup [--full | --settings-only]
  backups                    list them
  backup-key                 show the key that opens them
  restore [--yes] BACKUP
  restore --undo             back to the database from before the restore

Maintenance
  migrate                    bring the database up to this version
  verify-audit-log
  healthcheck
  compare-v1 [DAYS]          compare with Sentinel 1
  version

Without a command, the server starts.";

/// Answers what takes no configuration. Says whether that was all.
pub fn needs_nothing(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("help" | "--help" | "-h") => println!("{HELP}"),
        Some("version" | "--version" | "-V") => println!("Sentinel {}", sentinel_core::VERSION),
        _ => return false,
    }
    true
}

/// Runs one command.
pub async fn run(config: &Config, command: &str, args: &[String]) -> anyhow::Result<()> {
    match command {
        "export" => export(config, args).await,
        "import" => import(config, args).await,
        "reset-user" => reset_user(config, args).await,
        "migrate" => migrate(config, args).await,
        "verify-audit-log" => verify_audit_log(config).await,
        "load-breached-passwords" => load_breached_passwords(config, args.first().map(String::as_str)).await,
        "setup-code" => setup_code(config).await,
        "healthcheck" => healthcheck(config).await,
        "backup" => backup(config, args).await,
        "backups" => list_backups(config).await,
        "backup-key" => backup_key(config),
        "restore" => restore_command(config, args).await,
        "compare-v1" => compare_v1(config, args).await,
        other => anyhow::bail!("there is no command {other:?}; see: sentinel help"),
    }
}

/// The database, for a command that does not bring it up to date itself.
async fn ready(config: &Config) -> anyhow::Result<Store> {
    let store = connect_for_command(config).await?;
    anyhow::ensure!(
        store.schema_version().await?.is_some(),
        "the database is empty. Start the server once, or run: sentinel migrate"
    );
    anyhow::ensure!(
        !store.needs_migration().await?,
        "the database belongs to an older version. Start the server once, or run: sentinel migrate"
    );
    Ok(store)
}

/// `sentinel export [FILE]`.
async fn export(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let file = match args {
        [] => None,
        [f] if f == "-" => None,
        [f] if !f.starts_with("--") => Some(f),
        _ => anyhow::bail!("usage: sentinel export [FILE]"),
    };
    let made = command::export_hosts(&ready(config).await?).await?;
    match file {
        Some(f) => std::fs::write(f, &made.csv).with_context(|| format!("writing {f}"))?,
        None => print!("{}", made.csv),
    }
    eprintln!("Hosts exported: {}.", made.hosts);
    if made.left_out > 0 {
        eprintln!(
            "{} have neither an address nor a DNS name, such as websites, and were left out.",
            made.left_out
        );
    }
    Ok(())
}

/// `sentinel import FILE [--yes]`: says what it would do, and asks.
async fn import(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (file, sure) = match args[..] {
        ["--yes", f] | [f, "--yes"] => (f, true),
        [f] if !f.starts_with("--") => (f, false),
        _ => anyhow::bail!("usage: sentinel import FILE [--yes]"),
    };
    let text = if file == "-" {
        std::io::read_to_string(std::io::stdin()).context("reading standard input")?
    } else {
        std::fs::read_to_string(file).with_context(|| format!("reading {file}"))?
    };
    let store = ready(config).await?;
    let would = command::import_hosts(&store, &text, false).await?;
    for (line, why) in &would.wrong {
        println!("Line {line}: {why}");
    }
    anyhow::ensure!(
        would.wrong.is_empty(),
        "nothing was added; lines that need attention: {}",
        would.wrong.len()
    );
    println!(
        "New hosts: {}. Here already, and left as they are: {}.",
        would.added.len(),
        would.here
    );
    if would.added.is_empty() {
        return Ok(());
    }
    if !sure {
        anyhow::ensure!(file != "-", "nothing was added; add --yes to add them");
        let answer = ask("Type yes to add the new ones: ")?;
        anyhow::ensure!(answer.eq_ignore_ascii_case("yes"), "nothing was added");
    }
    let done = command::import_hosts(&store, &text, true).await?;
    anyhow::ensure!(
        done.wrong.is_empty(),
        "something changed in the meantime, so nothing was added; try again"
    );
    println!("Hosts added: {}. Each is checked by ping.", done.added.len());
    Ok(())
}

/// `sentinel reset-user NAME`.
async fn reset_user(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let mut what = command::Reset {
        password: true,
        ..Default::default()
    };
    let mut name = None;
    for a in args {
        match a.as_str() {
            "--second-step" => what.second_step = true,
            "--only-second-step" => (what.second_step, what.password) = (true, false),
            "--turn-on" => what.turn_on = true,
            a if !a.starts_with("--") && name.is_none() => name = Some(a),
            _ => {
                anyhow::bail!(
                    "usage: sentinel reset-user NAME [--second-step | --only-second-step] [--turn-on]"
                )
            }
        }
    }
    let name = name.context("whose? usage: sentinel reset-user NAME")?;
    let store = ready(config).await?;
    let (key, _) = load_or_create_key(config.secret_key.as_ref(), &config.secrets_dir)?;
    let settings = Settings::new(store.clone(), Arc::new(KeyRing::new(key)));
    let accounts = sentinel_server::accounts::Accounts::new(store.clone(), settings);
    let done = command::reset_user(&store, &accounts, name, what).await?;
    if let Some(p) = &done.password {
        println!("New password for {}: {}", done.username, p.as_str());
        println!("It works once: the next sign-in asks for another one.");
    }
    if what.second_step {
        println!("The next sign-in sets up a new second step.");
    }
    println!("{} is signed out everywhere.", done.username);
    Ok(())
}

/// `sentinel migrate`: what the server does when it starts, without
/// starting it.
async fn migrate(config: &Config, args: &[String]) -> anyhow::Result<()> {
    anyhow::ensure!(args.is_empty(), "usage: sentinel migrate");
    let (store, backups) = backups_for_command(config).await?;
    if store.schema_version().await?.is_some() && !store.needs_migration().await? {
        println!("The database is up to date.");
        return Ok(());
    }
    let run = back_up_before_update(config, &store, &backups).await?;
    store.migrate().await?;
    if let Some(run) = run {
        backups.record(&run).await?;
        if let Some(file) = &run.file {
            println!("Backed up first: {file}");
        }
    }
    println!("The database now belongs to Sentinel {}.", sentinel_core::VERSION);
    Ok(())
}

/// A new version is about to change the database, which an older one cannot
/// use afterwards: back it up first. Without a place for backups the update
/// goes on, as before there were any; when the backup itself fails, it does
/// not.
pub async fn back_up_before_update(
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
    tracing::info!("this version changes the database; backing it up first");
    let run = backups.before_update().await.context(
        "the backup before the update failed, so the database was left as it was. Fix the cause, go back \
         to the version before, or set SENTINEL_BACKUP_BEFORE_UPDATE=off to update without a backup",
    )?;
    Ok(Some(run))
}

/// After a restore the database belongs to other keys than the ones in use;
/// they lie ready beside them.
pub async fn adopt_keys(config: &Config, store: &Store) -> anyhow::Result<()> {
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

/// `sentinel backup [--settings-only]`: makes a backup now.
async fn backup(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let (store, backups) = backups_for_command(config).await?;
    let contents = match args {
        [] => backups.contents().await?,
        [a] if a == "--settings-only" => Contents::Settings,
        [a] if a == "--full" => Contents::Full,
        _ => anyhow::bail!("usage: sentinel backup [--full | --settings-only]"),
    };
    let made = backups.run(Reason::Manual, contents, "").await?;
    backups::audit_command(&store, &made).await?;
    println!("Backup made: {} ({})", made.name, size(made.bytes));
    println!("In {}", backups.shelf().dir().display());
    Ok(())
}

/// `sentinel backups`: lists them.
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

/// `sentinel backup-key`: shows the key, for the person who keeps it.
/// The web interface never does.
fn backup_key(config: &Config) -> anyhow::Result<()> {
    let key =
        sentinel_server::secrets::load_or_create_backup_key(config.backup_key.as_ref(), &config.secrets_dir)?;
    println!("Backup key: {}", key.to_text().as_str());
    println!("Keep it away from this server, such as in a password manager. A backup opens only with it.");
    Ok(())
}

/// `sentinel restore [--yes] BACKUP`, `restore --undo`.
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
            "usage: sentinel restore [--yes] BACKUP (a name from `backups`, or a path), or \
             sentinel restore --undo"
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
        println!("The audit log in the backup is broken; see: sentinel verify-audit-log");
    }
    println!("The database from before is kept for a week. To go back to it: sentinel restore --undo");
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

/// `sentinel setup-code`: prints a fresh code for first-run setup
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

/// `sentinel load-breached-passwords FILE`: loads SHA-1 hashes (one
/// per line, `HASH` or `HASH:count`; `-` reads standard input) into the
/// offline breached-password list.
async fn load_breached_passwords(config: &Config, file: Option<&str>) -> anyhow::Result<()> {
    let Some(file) = file else {
        anyhow::bail!("usage: sentinel load-breached-passwords FILE (or - for standard input)");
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

/// `sentinel compare-v1 [DAYS]`: what Sentinel 1 and this server say
/// of the same devices, and where they differ. Changes nothing.
async fn compare_v1(config: &Config, args: &[String]) -> anyhow::Result<()> {
    let days = match args {
        [] => 7,
        [days] => days
            .parse()
            .ok()
            .filter(|d| (1..=365).contains(d))
            .context("how many days to compare: a number from 1 to 365")?,
        _ => anyhow::bail!("usage: sentinel compare-v1 [DAYS]"),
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

/// `sentinel verify-audit-log`: checks the audit log's hash chain and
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

/// `sentinel healthcheck`: asks the running server's `/health`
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
