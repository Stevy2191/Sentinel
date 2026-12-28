# Restore a backup

A restore makes Sentinel what it was when the backup was made. It builds a
second database beside the one in use, checks it, and only then lets them
change places. If anything goes wrong on the way, nothing has changed. The
database from before is kept for a week.

## Restore on this server

1. Open **Admin > Backups** and choose **Restore…** beside a backup. For one
   that is on your computer, choose **Upload backup to restore** first.
2. Choose **Restore**. The page waits until Sentinel has started again.
3. Sign in again. Everybody has to.

A backup made with another backup key says **Other backup key**: use the
command, which asks for that key.

## With the command

The commands on this page start in the folder of `compose.yaml`. Not sure which that is?
`docker compose ls` shows it.

1. List the backups, newest first:

   ```
   docker compose exec sentinel /usr/bin/sentinel-server backups
   ```

2. Restore one by its name:

   ```
   docker compose exec sentinel /usr/bin/sentinel-server restore NAME
   ```

   Type `yes` when it asks. Sentinel starts again by itself.

3. Sign in again. Everybody has to.

## Go back

If the restore was a mistake, this brings back the database from before it:

```
docker compose exec sentinel /usr/bin/sentinel-server restore --undo
```

It works for a week, or until the next restore. The same command again
returns to the restored one.

## The server is gone

You need a copy of a backup, and the [backup key](backups.md#save-the-backup-key).

1. Install Sentinel on the new machine: step 1 of
   [Install with Docker Compose](install-with-docker-compose.md). A new
   database password is fine. Do not create an account.
2. Open it in a browser. On the setup page choose **Have a backup of another
   Sentinel? Restore it instead**.
3. Enter the [setup code](first-run-setup.md#the-setup-code), choose the backup
   file, enter the backup key, and choose **Restore**.
4. Sign in with your old account. The new server now also uses the old
   backup key, so the one you saved stays the right one.

Or without a browser: put the backup next to `compose.yaml`, then

```
chmod 644 NAME
docker compose cp NAME sentinel:/var/lib/sentinel/backups/
docker compose exec sentinel /usr/bin/sentinel-server restore NAME
```

Type `yes`, then the backup key.

## Go back to the version before an update

Sentinel makes a backup before an update changes the database. An older
version can use only that one.

1. Find it: its name ends in `-update.backup`.

   ```
   docker compose exec sentinel /usr/bin/sentinel-server backups
   ```

2. Set the version you had in `.env`, for example
   `SENTINEL_IMAGE=ghcr.io/stevy2191/sentinel:sha-...`
3. Restore with that version, then start it:

   ```
   docker compose stop sentinel
   docker compose run --rm sentinel restore NAME
   docker compose up -d
   ```

## Afterwards

- **Alerts** of problems that were open in the backup wait until each check
  has run again, 15 minutes at most. Messages and tickets that were about to
  be sent when the backup was made are not sent.
- **Settings only:** there are no problems and no measurements; graphs start
  over.
- **What came after the backup** is not in it: hosts added since, tickets
  opened since.
- The restore is in the [audit log](audit-log.md).

## If something goes wrong

| What you see | What to do |
| --- | --- |
| `the backup does not open` | The file is damaged, or this is not its key. Try another backup |
| `the backup is cut off` | It was not copied completely. Copy it again |
| `made by a newer Sentinel` | Update Sentinel first, then restore |
| `this backup needs TimescaleDB` | Put the version it names in the `image` line of `db` in `compose.yaml`, run `docker compose up -d`, restore, and change it back |
| `SENTINEL_SECRET_KEY is set to another key` | Take that line out of your configuration, run `docker compose up -d`, and try again |
| `may not create databases` | Only with a database of your own: run what the message says as its administrator |
| `Permission denied` | Run the `chmod` in step 2, then copy the file again |
| `No space left on device` | The second database needs as much room as the first. Free some |
