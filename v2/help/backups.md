# Backups

Sentinel backs up its own database every night at 2:00, and again before an
update changes the database. The backups are encrypted. To use one, see
[Restore a backup](restore.md).

**Admin > Backups** lists them, for administrators only.

## Save the backup key

Do this once, right after installing. A backup opens only with this key, and
if the server is lost, the key on it is lost too.

```
docker compose exec sentinel /usr/bin/sentinel-server backup-key
```

Keep what it prints away from the server, for example in your password
manager, then choose **I saved it** on the Backups page. Sentinel never shows
the key in the browser.

## What is in a backup

| Kind | What |
| --- | --- |
| **Full** (as set) | Everything: hosts, settings, people, problems and all measurements |
| **Settings only** | What people set up, and the audit log. No problems, tickets or measurements. Small and quick |

Both also hold the server's secret key, sealed with the backup key, so the
passwords Sentinel stores work again after a restore. Sign-in sessions are in
neither: after a restore everybody signs in again.

Take the check off **Problems and measurements** on the Backups page to make
only the small ones.

## Make one now

Choose **Back up now**. Or on the server:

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

**Change** on the Schedule card sets when the nightly one is made and how many
are kept. These are the settings behind it; preset them as in
[Configuration](configuration.md).

| Setting | Default | What |
| --- | --- | --- |
| `backup.nightly` | on | A backup every night |
| `backup.time` | `02:00` | When, in the time zone of the top folder. A night the server was off is made up for when it starts |
| `backup.trial` | on | [Try one](#does-it-restore) every week |
| `backup.contents` | `full` | `full` or `settings` |
| `backup.keep_daily` | 14 | Days |
| `backup.keep_weekly` | 8 | Weeks |
| `backup.keep_monthly` | 12 | Months |

## Does it restore?

Once a week Sentinel restores the newest backup into a second database, checks
it and throws it away again. **Verified** in the list says when that worked.
It needs as much free disk space as the database takes. If your database is on
another machine, or there is not enough room, turn it off with **Change** on
the Schedule card.

## When a backup fails

The **sentinel** host has a service named **Backup**, which opens a problem
like any other check:

- **WARN** when the last backup failed, when one that was tried does not
  restore, or when it cannot be copied elsewhere. Sentinel tries again every
  hour.
- **CRIT** when there has been no backup for two days.

It says why. [System health](system-health.md) shows the same. If you turn the
nightly backups off, it stays quiet.

## Before an update

When a new version has to change the database, it makes a full backup first.
If that fails, Sentinel stops and leaves the database as it was; the log says
why. To update without a backup, set `SENTINEL_BACKUP_BEFORE_UPDATE` to `off`.

## Installed before December 26, 2026?

Backups need a volume that older copies of `compose.yaml` do not have. Get
the new one, in the folder of Sentinel; your settings are in `.env` and stay:

```
cp compose.yaml compose.old.yaml
curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/compose.yaml
docker compose pull
docker compose up -d
```

If you changed `compose.yaml` yourself, add the two `sentinel-backups` lines
to yours instead.

## Keep copies somewhere else

The backups are on the same machine as Sentinel. That helps after a mistake
or a failed update, not when the machine is gone. So let Sentinel copy each
one to another place: choose **Change** on the **Copies elsewhere** card.

| Where | What it needs |
| --- | --- |
| **Windows share or NAS** | The share, such as `\\nas\backups\sentinel`, and an account that may write there. With a Windows domain, write the user as `EXAMPLE\backup` |
| **S3 storage** | The address of the service, the bucket, a key ID and its secret key. Amazon, Backblaze B2, Cloudflare R2, Wasabi and most NAS systems offer it. The key has to list, write and delete |

**Test** writes a small file there and removes it. After **Save**, the backups
that are here follow within a minute, and each new one as soon as it is made.

- The copies are encrypted, like the backups. Keep the
  [backup key](#save-the-backup-key) in a third place, not beside them.
- As many are [kept](#which-ones-are-kept) there as here. Sentinel removes old
  ones by their name and leaves other files alone.
- Give each Sentinel server a folder of its own.
- Use an account for this alone, which can reach nothing else.
- Sentinel looks every hour whether all are there. When it cannot copy for two
  hours, the **Backup** service says so.

To use a copy, download it from there and choose **Upload backup to restore**,
or see [The server is gone](restore.md#the-server-is-gone).

You can also choose **Download** beside a backup, or copy it on the server:

```
docker compose cp sentinel:/var/lib/sentinel/backups/NAME .
```

## If something goes wrong

| What you see | What to do |
| --- | --- |
| `there is no place for backups` | The volume is missing: see [above](#installed-before-december-26-2026) |
| `another backup is running` | Wait until it is done |
| `No space left on device` | Free some space, or keep fewer backups |
| `does not accept the user name or password` | Type the password again. For a domain account, put the domain in front: `EXAMPLE\backup` |
| `may not do that there` | The account or key may not write or delete in this folder |
| `server version mismatch` | The database is newer than PostgreSQL 16. See [Database requirements](database.md) |
