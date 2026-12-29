# Backups (developer notes, P4-H1 to H3)

| Where | What |
| --- | --- |
| `crates/sentinel-offsite` | Copies on a share or in S3 storage. No database |
| `crates/sentinel-backup` | No database, no async. `key` (the backup key), `file` (the encrypted format), `shelf` (folder, names, which to keep), `pg` (`pg_dump`, `pg_restore`) |
| `crates/sentinel-server/src/backups/` | When: nightly, before an update, on request. Records each in `backup_runs` (migration 0110), removes old ones |
| `crates/sentinel-server/src/backups/restore.rs` | A restore from start to end |
| `crates/sentinel-store/src/restore.rs` | Its part on the database server: the second database, the swap, the way back |
| `crates/sentinel-server/src/backups/desk.rs`, `api/backups.rs` | The Backups page: one job at a time in the background, and the API |
| `web/src/pages/Backups.tsx`, `web/src/backups/` | The page |
| `sentinel-server backup`, `backups`, `backup-key`, `restore` | Commands, in `main.rs` |
| User-facing | `v2/help/backups.md`, `v2/help/restore.md` |

## The one place that starts programs

`pg.rs` runs PostgreSQL's own `pg_dump` and `pg_restore`. Nothing else in the server may start a
program: `clippy.toml` refuses `Command` everywhere, and only `pg.rs` has the
exception. (On a host with the agent, its updater runs the package manager; see
[agent.md](agent.md). It also runs the scripts that its administrator put there.) The arguments are fixed, there is no shell, the environment is
emptied first, and the password goes in the environment, never the arguments.
The image has the program and its libraries in `/usr/lib/sentinel/pg`
(`SENTINEL_PG_DIR`); elsewhere it is looked up on the `PATH`.

`LD_LIBRARY_PATH` is set for the program only, so its OpenSSL and friends are
never loaded into the server.

## What each kind holds (the trial)

Tried with TimescaleDB 2.30.1 on 3.5 million points, 19 of 30 chunks
compressed, three continuous aggregates:

- **Full:** a plain `pg_dump -Fc` of the whole database. Restored between
  `timescaledb_pre_restore()` and `timescaledb_post_restore()` every count,
  sum, compressed chunk and policy was the same. 436 MB became 86 MB in 2
  seconds, and took 7 to restore. `pg_dump` warns about circular foreign keys
  in TimescaleDB's catalog; that is harmless.
- **Settings:** the same with `--exclude-table-data` for `HISTORY` and for
  everything in `_timescaledb_internal`. The catalog still lists the chunks,
  now empty, so a restore has to drop them.
- The dump goes through a pipe, so no plain copy ever touches the disk.
  `pg_restore` reads one from a pipe too, but stops before its end: whoever
  feeds it must read on to the last chunk, or a cut-off file goes unnoticed.

A new table is in every backup unless it is listed in `NEVER` or `HISTORY`
(`pg.rs`). A test fails when a table in a backup refers to one that is not.

## The file

See the top of `file.rs`. AES-256-GCM in 1 MiB chunks, each file with a key of
its own; chunks cannot be changed, swapped or cut off unnoticed. The header
(when, why, which versions, which key) is readable without the key and
authenticated with it. Since only someone with the key can make a file that
opens, a restore never runs SQL from a stranger.

The install's secret key (`master.key`) is sealed inside, so that a file and
the backup key are all it takes to rebuild a server.

## The backup key

32 random bytes in `backup.key` beside `master.key`, or `SENTINEL_BACKUP_KEY`.
It is written with letters that cannot be mistaken and a checksum. **It is
shown by a command only, never by the API.** Whoever has it and a backup has
every stored password, which an administrator in the browser does not; on the
server's own command line they do anyway.

## When

- `backups::spawn` looks every minute whether the last time the nightly one was
  due has a file. There is no other state, so it survives restarts and catches
  up. After a failure it waits an hour.
- Before `Store::migrate` changes a database in use, `before_update` makes a
  full one. Without a place to put it, the update goes on with a warning; when
  the backup itself fails, the server stops, with the database untouched.
- A lock on `.lock` in the folder keeps two from running at once, also a
  command beside the server.

## How it knows that they work

- `health::backup_component` judges the part `backup` of the "sentinel" host
  (migration 0112) from `store::backups::doing`: `failing` when the newest run
  or the newest trial failed, `late` 50 hours after the last good one, or after
  the first account, migration 0112 or a restore if that is later.
- `Backups::weekly_trial` runs after the nightly backup is there: the newest
  file goes through the same steps as a restore, up to the swap, into
  `<db>_restoring`, which is then dropped. What came of it is in
  `backup_trials`. It does not start without 1.25 times the size of the
  database, and 1 GB, free on this machine: a full disk would stop the
  database in use. A failed trial is repeated with the next backup.

## Copies elsewhere

`sentinel-offsite` lists, writes and removes files on an SMB share (`smb2`) or
in S3 storage (`rusty-s3` signs, `reqwest` sends); it knows nothing about
backups. `backups/copies.rs` decides what goes where.

- **Nothing is remembered about single files.** Each time, what is there is
  compared with what is here, by name and size, and the rules for how many to
  keep apply to both together (`surplus_of`, from the names alone). So an empty
  new server that is given the old folder adds to it and does not empty it.
- **A file has its name only when it is whole:** on a share it is written as
  `NAME.part` and renamed; S3 shows an upload in parts only at its end.
- **When:** a mark of the settings and the names here is looked at every 20
  seconds; when it changes, or after an hour, it compares. It has a task of its
  own, so a slow line does not hold up the nightly backup.
- **The place's password goes only to the server it was typed for:** another
  server needs it again (`Settings::retype`), also for a test.
- **SMB:** signed, never as a guest. **S3:** errors never hold the address,
  since the signature is in it.
- `backup_copies` (0113) has one row. An error that lasts two hours makes the
  `Backup` part `failing`; a NAS that restarts does not.

## Restore

1. The key is tried on the file before anything else. A schema newer than
   this version's is refused; an older one is migrated in step 4.
2. The backup's keys are laid beside the ones in use (`master.key.<id>`,
   `backup.key.<id>`).
3. `<db>_restoring` is made with the TimescaleDB version of the backup.
   `pg_restore` gets the decrypted dump through a pipe. The dump counts only
   once its last chunk was checked.
4. In the new database: `timescaledb_post_restore`, empty chunks dropped
   (settings only), migrations, the averages worked out up to the backup (the
   policies look back an hour only, so there would be a gap), `ANALYZE`.
5. Checks: the key fits the database; the audit chain is reported.
6. `settle_restored`: queued messages, webhooks and ticket jobs are canceled,
   and the restore is recorded (`restores`, migration 0111) and audited.
7. The swap: connections to both databases are refused and ended, the names
   change in one transaction, and `<db>` opens again. The old one is
   `<db>_before_restore`, closed; it is dropped after 7 days or by the next
   restore. `restore --undo` swaps them back.

Until step 7 a failure drops `<db>_restoring` and the keys of step 2.

**The running server** is not told; it notices. All connections of a pool must
go to the same database (its oid, `one_database` in the store). The first new
connection after a swap does not, so `Store::replaced` fires, the server ends,
and Docker starts it again: nothing old stays in memory (#28).

**Which keys count** is in the database (`secrets.key_id`, `backup.key_id`).
At the start `secrets::adopt` takes the matching ones into use and keeps the
others beside them. That is why going back needs no special case.

**TimescaleDB's worker** of a database ends with its connections and does not
come back after a rename. `Store::ensure_worker` starts it, after the swap and
at every start of the server; without it nothing would be compressed or removed any more.

**Alerts:** `alert_pause` says `restored` for a problem from the backup until
its check has run after the restore, at most 15 minutes.

## The page

- **Administrators only.** Downloading and restoring need a recent second
  step. All of it is audited.
- **A restore from the page takes only backups of a key this server has.**
  Anyone could make a file with a key of their own, administrators in it
  included, and a restore runs what is in the file as the owner of the
  database. Another key needs the command, on the server.
- **An empty server takes a backup of any key** on its setup page
  (`/setup/restore`): there is nothing on it yet to protect. The setup code
  starts the upload; from then on its id, 128 random bits, is enough. Every
  request checks that there is still no account. After the restore the server
  no longer knows the id and answers 404, so the page goes to sign-in.
- **Uploads come in parts** of 16 MB (32 at most): proxies in front refuse
  large requests, Cloudflare from 100 MB. `POST uploads` gives an id,
  `PUT uploads/{id}?at=` takes the parts in order (the last one may come
  twice), and `POST uploads/{id}` checks the file and puts it with the others.
  The parts are the only requests that may hold something other than JSON.
- **While it restores** the page asks for `GET /backups` until the new server
  answers 401, which opens the sign-in page. A restore that fails leaves its
  error in `job`.

## Tests

`./scripts/offsite-servers.sh` starts a Samba share and S3 storage, and prints
what to set for the tests of the copies; without it they do nothing. CI has them.

`cargo test -p sentinel-backup`, and `tests/backups.rs`, `tests/restore.rs` and `tests/backups_api.rs`
against a real database (needs `pg_dump` and `pg_restore` 16, on the `PATH` or in `SENTINEL_PG_DIR`; `pg_restore` 17 and newer do not work with PostgreSQL 16). CI's image job makes a backup
inside the finished container, throws the server and its database away, and
restores onto a new one.
