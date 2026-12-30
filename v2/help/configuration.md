# Server configuration and the secret key

Most of Sentinel is set up in the web interface. A few things have to be
known before the server starts; those come from environment variables
(in Docker Compose, the `environment:` section of the `sentinel` service).

If anything is wrong, the server stops at start and lists **every**
problem at once, each naming its variable.

## Environment variables

| Variable | Default | What |
| --- | --- | --- |
| `SENTINEL_DATABASE_URL` | (required) | The database, e.g. `postgres://sentinel:PASSWORD@db:5432/sentinel`. See [Database requirements](database.md) |
| `SENTINEL_DATABASE_PASSWORD` | (none) | The database password on its own, used in place of one in the URL. Any characters work, with no URL escaping |
| `SENTINEL_DATABASE_MAX_CONNECTIONS` | `20` | Largest number of database connections (1 to 1000) |
| `SENTINEL_DATABASE_WAIT_SECONDS` | `60` | How long to wait for the database at start (0 to 3600) |
| `SENTINEL_LISTEN` | `127.0.0.1:3101` | Address and port the server listens on. Use `0.0.0.0:3101` in a container |
| `SENTINEL_SECRETS_DIR` | `/var/lib/sentinel/secrets` | Folder for the secret key file (absolute path) |
| `SENTINEL_WEB_DIR` | `/usr/share/sentinel/web` | Folder with the built web interface. Without it, Sentinel serves only the API |
| `SENTINEL_TRUSTED_PROXIES` | `127.0.0.0/8, ::1` | Reverse proxies whose `X-Forwarded-*` headers are believed. See [Running behind a reverse proxy](reverse-proxy.md) |
| `SENTINEL_CHECKS` | `on` | Set to `off` to open Sentinel without running any check or trigger, for example to look around in a restored copy |
| `SENTINEL_BACKUP_DIR` | `/var/lib/sentinel/backups` | Folder for [backups](backups.md) (absolute path) |
| `SENTINEL_BACKUP_BEFORE_UPDATE` | `on` | Set to `off` to update without making a backup first |
| `SENTINEL_BACKUP_KEY` | (none) | The backup key itself, instead of the key file `backup.key` in the secrets folder |
| `SENTINEL_PG_DIR` | (none) | Folder with `bin/pg_dump` and `bin/pg_restore`. Set in Sentinel's image; elsewhere they are looked up on the `PATH` |
| `SENTINEL_BUILD` | (none) | Which build this is, for System health and About. Set in Sentinel's image; leave it alone |
| `SENTINEL_SECRET_KEY` | (none) | The secret key itself, instead of the key file. See below |

`SENTINEL_DATABASE_URL`, `SENTINEL_DATABASE_PASSWORD`,
`SENTINEL_BACKUP_KEY` and `SENTINEL_SECRET_KEY` can also be read from a file, for Docker or
Kubernetes secrets: add `_FILE` to the name and set it to the file's path
(not both forms at once).

Passwords in these variables are never written to the log. A variable
that starts with `SENTINEL_` but is not one Sentinel knows gets a warning
in the log, which catches typos.

## Settings you can preset

These variables give a setting its **first** value only. After the first
start, the value saved in Sentinel wins: change it in **Admin > Settings**,
not in the environment. (Sentinel logs a note when it keeps a saved value
over the variable.)

| Variable | Setting | What |
| --- | --- | --- |
| `SENTINEL_EXTERNAL_URL` | `general.external_url` | The address people use to reach Sentinel, e.g. `https://monitor.example.org`. Used in links in emails |
| `SENTINEL_SERVER_NAME` | `general.server_name` | Name shown in the title bar and in messages (default `Sentinel`), e.g. `Sentinel HQ` |
| `SENTINEL_SMTP_HOST` | `smtp.host` | Mail server for invitations and password resets |
| `SENTINEL_SMTP_PORT` | `smtp.port` | Its port (default 587) |
| `SENTINEL_SMTP_SECURITY` | `smtp.security` | `starttls` (default: plain connection upgraded to TLS, port 587), `tls` (TLS from the start, port 465) or `none` (no encryption; only for a relay on the local network, port 25) |
| `SENTINEL_SMTP_USERNAME` | `smtp.username` | Sign-in name for the mail server, if it needs one |
| `SENTINEL_SMTP_PASSWORD` | `smtp.password` | Its password; stored encrypted |
| `SENTINEL_SMTP_FROM` | `smtp.from` | Sender address, e.g. `sentinel@example.org` |
| `SENTINEL_HEARTBEAT_URL` | `heartbeat.url` | Address outside that is called every minute while all is well; stored encrypted. See [Who watches Sentinel?](who-watches-sentinel.md) |
| `SENTINEL_UPDATES_LOOK` | `updates.look` | Look once a day for a newer Sentinel (default `true`). Set `false` on servers without internet access. See [About Sentinel, and updates](about-sentinel.md) |
| `SENTINEL_SESSION_IDLE_MINUTES` | `security.session_idle_minutes` | Sign people out after this many minutes without using Sentinel (default 480, 8 hours; 0 = only the 30-day limit). See [Signing in](signing-in.md) |
| `SENTINEL_BREACHED_PASSWORD_CHECK_ONLINE` | `security.breached_password_check_online` | Check new passwords against the online breach list (default `true`). Set `false` on servers without internet access. See [Local accounts and passwords](local-accounts.md) |
| `SENTINEL_RETENTION_METRICS_RAW_DAYS` | `retention.metrics_raw_days` | Days to keep every measurement as taken (default 30). See [How long data is kept](data-retention.md) |
| `SENTINEL_RETENTION_METRICS_5M_DAYS` | `retention.metrics_5m_days` | Days to keep 5-minute averages (default 365) |
| `SENTINEL_RETENTION_METRICS_1H_DAYS` | `retention.metrics_1h_days` | Days to keep hourly averages (default 1825, five years). Daily averages are kept forever |
| `SENTINEL_RETENTION_DELIVERY_LOG_DAYS` | `retention.delivery_log_days` | Days to keep messages in the delivery log (default 90) |
| `SENTINEL_RETENTION_DEVICE_CONFIGS_DAYS` | `retention.device_configs_days` | Days to keep old [configurations of devices](config-backup.md) (default 730, two years). The newest of each device always stays |
| `SENTINEL_ALERTS_DIGEST_SECONDS` | `alerts.digest_seconds` | Seconds between two alert messages to one address; what comes in between arrives as one message (default 10, 0 = at once). See [Alerts](alerts.md#many-at-once) |
| `SENTINEL_CHANGES_REVIEW_ALL` | `changes.review_all` | `true` keeps [every change of the configuration](pending-changes.md) until somebody activates it (default `false`) |
| `SENTINEL_ALERTS_STORM_MESSAGES` | `alerts.storm_messages` | After this many messages to one address in 10 minutes, one every 5 minutes (default 20) |
| `SENTINEL_ALERTS_ACK_LINK_HOURS` | `alerts.ack_link_hours` | How long the Acknowledge button in a message works (default 24 hours, 0 = no button). See [Alerts](alerts.md#acknowledge-from-the-message) |
| `SENTINEL_TOOLS_TARGETS` | `tools.targets` | What port and certificate checks may ask besides hosts in Sentinel, e.g. `10.20.0.0/16, *.example.org` (default: nothing). See [Network tools](network-tools.md#what-tools-may-ask) |
| `SENTINEL_RETENTION_STATE_HISTORY_DAYS` | `retention.state_history_days` | Days to keep the state changes of hosts and services (default 365) |
| `SENTINEL_HOSTS_RETIRED_AFTER_DAYS` | `hosts.retired_after_days` | Days a host is down until Sentinel asks whether to remove it (default 30). See [Retired hosts](retired-hosts.md) |
| `SENTINEL_BACKUP_NIGHTLY` | `backup.nightly` | A backup every night (default `true`). See [Backups](backups.md) |
| `SENTINEL_BACKUP_TRIAL` | `backup.trial` | Try a backup once a week (default `true`) |
| `SENTINEL_BACKUP_TIME` | `backup.time` | When, such as `02:00` (the default) |
| `SENTINEL_BACKUP_CONTENTS` | `backup.contents` | `full` (default) or `settings` |
| `SENTINEL_BACKUP_KEEP_DAILY` | `backup.keep_daily` | Days to keep a nightly backup of (default 14) |
| `SENTINEL_BACKUP_KEEP_WEEKLY` | `backup.keep_weekly` | Weeks to keep one of (default 8) |
| `SENTINEL_BACKUP_KEEP_MONTHLY` | `backup.keep_monthly` | Months to keep one of (default 12) |
| `SENTINEL_CONCURRENCY_ICMP` | `scheduler.concurrency_icmp` | Most ping checks running at once (default 64). See [How checks are scheduled](check-scheduling.md) |
| `SENTINEL_CONCURRENCY_TCP` | `scheduler.concurrency_tcp` | Most TCP port checks running at once (default 128) |
| `SENTINEL_CONCURRENCY_HTTP` | `scheduler.concurrency_http` | Most website and certificate checks running at once (default 128) |
| `SENTINEL_CONCURRENCY_DNS` | `scheduler.concurrency_dns` | Most DNS and domain expiry checks running at once (default 32) |
| `SENTINEL_CONCURRENCY_SNMP` | `scheduler.concurrency_snmp` | Most network devices read over SNMP at once (default 64) |
| `SENTINEL_CONCURRENCY_LATENCY` | `scheduler.concurrency_latency` | Most [latency targets](latency.md) at once (default 500); each has its place nearly all the time |

Some have no variable:

- `look.theme` (`dark`, `light` or `system`), `look.fun` (jokes), `alerts.jokes` (a funny last line in alerts, off by default) and
  `look.eye` (the living eye), under **Look** in [Settings](settings.md).
- `assistants.enabled` (default `false`) and `assistants.small_actions` (`ask`,
  the default, or `allow`): whether [AI assistants](ai-assistants.md) may
  connect, and whether they acknowledge, comment and check now without a yes.
- `maps.tiles` (`off`, `openstreetmap` or `own`), `maps.tiles_url` and
  `maps.tiles_credit`: what the [map of the sites](maps.md) stands on.
- `maps.search` (`openstreetmap`, `off` or `own`) and `maps.search_url`: who
  [finds addresses](maps.md#search-for-an-address).
- `on_call.enabled`: people take turns, on the [On-call](on-call.md) page.
- `backup.copies` (`none`, `share` or `s3`); `backup.share_path`,
  `backup.share_user`, `backup.share_password` (stored encrypted);
  `backup.s3_url`, `backup.s3_region`, `backup.s3_bucket`, `backup.s3_folder`,
  `backup.s3_key_id` and `backup.s3_secret` (stored encrypted), on the
  [Backups](backups.md#keep-copies-somewhere-else) page.
- `directory.enabled`, `directory.servers`, `directory.account`,
  `directory.password` (stored encrypted) and `directory.ca`, in **Admin >
  Authentication**. See [Sign in with Active Directory](active-directory.md).
- `security.local_networks` and `security.admin_sign_in_notice`, there too. See
  [Local accounts](local-accounts.md#where-they-may-sign-in-from).
- `microsoft.enabled`, `microsoft.tenant_id`, `microsoft.client_id`,
  `microsoft.client_secret` (stored encrypted) and
  `microsoft.always_second_step`, in **Admin > Authentication**. See
  [Sign in with Microsoft](sign-in-with-microsoft.md).

## The secret key

Sentinel encrypts every password it stores (device logins, the mail
password, integration tokens) with a secret key that is **not** in the
database. Someone who copies the database cannot read those passwords
without the key.

On the first start, Sentinel creates the key file
`master.key` in `SENTINEL_SECRETS_DIR`, readable only by the Sentinel
user. It refuses to start if the file can be read by other users.

Instead of the file you can give the key in `SENTINEL_SECRET_KEY`
(32 random bytes in base64; make one with `openssl rand -base64 32`).

### Back up the key

**Back up the secrets folder (or the key) separately from the database
backups.** Keep it as carefully as the database itself.

- A database backup alone cannot reveal your stored passwords.
- But a restored database is only fully usable with the key it was made with.

Sentinel remembers a fingerprint of the key it used. If it starts with a
different key (a new install pointed at an old database, a lost volume),
it refuses to start and says so, rather than failing later.

### Lost secret key

If the key is gone for good, the encrypted passwords cannot be recovered.
Everything else (hosts, history, settings, users) is fine. To carry on with
a new key:

1. Stop Sentinel.
2. In the database, forget the old key's fingerprint:

   ```
   DELETE FROM settings WHERE key = 'secrets.key_id';
   ```

3. Start Sentinel with the new key (an empty secrets folder makes a new
   one). It records the new key's fingerprint.
4. Enter every stored password again (Admin > Settings, credentials).
   Until you do, using an old one fails with "sealed with a different
   key" instead of sending a wrong password.
