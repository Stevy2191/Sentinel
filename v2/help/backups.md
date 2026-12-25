# Backups

Sentinel backs up its own database every night at 2:00, and again before an
update changes the database. The backups are encrypted. To use one, see
[Restore a backup](restore.md).

## Save the backup key

Do this once, right after installing. A backup opens only with this key, and
if the server is lost, the key on it is lost too.

```
docker compose exec sentinel /usr/bin/sentinel-server backup-key
```

Keep what it prints away from the server, for example in your password
manager. Sentinel never shows the key in the browser.

## What is in a backup

| Kind | What |
| --- | --- |
| **Full** (as set) | Everything: hosts, settings, people, problems and all measurements |
| **Settings only** | What people set up, and the audit log. No problems, tickets or measurements. Small and quick |

Both also hold the server's secret key, sealed with the backup key, so the
passwords Sentinel stores work again after a restore. Sign-in sessions are in
neither: after a restore everybody signs in again.

## Make one now

```
docker compose exec sentinel /usr/bin/sentinel-server backup
```

Add `--settings-only` for a small one. To see all of them:

```
docker compose exec sentinel /usr/bin/sentinel-server backups
```

## Which ones are kept

Of the nightly ones, the newest of each of the last 14 days, 8 weeks and 12
months. Of those made by hand, and of those made before an update, the last 5.

The settings below change that. Preset them as in
[Configuration](configuration.md).

| Setting | Default | What |
| --- | --- | --- |
| `backup.nightly` | on | A backup every night |
| `backup.time` | `02:00` | When, in the time zone of the top folder. A night the server was off is made up for when it starts |
| `backup.contents` | `full` | `full` or `settings` |
| `backup.keep_daily` | 14 | Days |
| `backup.keep_weekly` | 8 | Weeks |
| `backup.keep_monthly` | 12 | Months |

## Before an update

When a new version has to change the database, it makes a full backup first.
If that fails, Sentinel stops and leaves the database as it was; the log says
why. To update without a backup, set `SENTINEL_BACKUP_BEFORE_UPDATE` to `off`.

## Installed before December 26, 2026?

Backups need a volume that older copies of `compose.yaml` do not have. Get
the new one; your settings are in `.env` and stay:

```
cd ~/sentinel
cp compose.yaml compose.old.yaml
curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/v2/v2/deploy/compose.yaml
docker compose up -d
```

If you changed `compose.yaml` yourself, add the two `sentinel-backups` lines
to yours instead.

## The same disk is not enough

The backups are on the same machine as Sentinel. That helps after a mistake
or a failed update, not when the machine is gone. Copy one somewhere else
from time to time:

```
docker compose cp sentinel:/var/lib/sentinel/backups/NAME .
```

## If something goes wrong

| What you see | What to do |
| --- | --- |
| `there is no place for backups` | The volume is missing: see [above](#installed-before-december-26-2026) |
| `another backup is running` | Wait until it is done |
| `No space left on device` | Free some space, or keep fewer backups |
| `server version mismatch` | The database is newer than PostgreSQL 16. See [Database requirements](database.md) |
