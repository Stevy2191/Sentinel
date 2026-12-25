# Backups (developer notes, P4-H1)

| Where | What |
| --- | --- |
| `crates/sentinel-backup` | No database, no async. `key` (the backup key), `file` (the encrypted format), `shelf` (folder, names, which to keep), `pg` (`pg_dump`) |
| `crates/sentinel-server/src/backups/` | When: nightly, before an update, on request. Records each in `backup_runs` (migration 0110), removes old ones |
| `sentinel-server backup`, `backups`, `backup-key` | Commands, in `main.rs` |
| User-facing | `v2/help/backups.md` |

## The one place that starts programs

`pg.rs` runs PostgreSQL's own `pg_dump`. Nothing else in Sentinel may start a
program: `clippy.toml` refuses `Command` everywhere, and only `pg.rs` has the
exception. The arguments are fixed, there is no shell, the environment is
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

## Tests

`cargo test -p sentinel-backup`, and `tests/backups.rs` against a real
database (needs `pg_dump` 16 on the `PATH`). CI's image job makes a backup
inside the finished container.
