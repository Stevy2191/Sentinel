# Database (developer notes)

Sentinel 2 keeps everything in one PostgreSQL 16 database with the
TimescaleDB extension. All access goes through the `sentinel-store` crate
(`crates/sentinel-store`), which uses [sqlx](https://docs.rs/sqlx) 0.9.

## How the server starts

1. `SENTINEL_DATABASE_URL` is read. The server refuses to start without it.
   `SENTINEL_DATABASE_PASSWORD`, when set, replaces the URL's password
   (`DbConfig::password`, applied to `PgConnectOptions`), so a password
   needs no URL escaping. `deploy/compose.yaml` uses it. Test:
   `crates/sentinel-store/tests/connect.rs`.
2. `Store::connect` opens the pool. It retries for up to 60 seconds, so the
   server can start before the database (as Docker Compose often does).
   The URL can hold a password: it is never logged; messages show only
   `host:port/database` (`DbConfig::describe`).
3. `Store::migrate` checks that TimescaleDB is installed and preloaded,
   then applies every new migration in order, inside sqlx's advisory lock
   (two servers starting together are safe).
4. Only then does the server listen (#62).

Startup is refused, with a message an administrator can act on, when:

| Situation | Error |
| --- | --- |
| Plain PostgreSQL, no TimescaleDB | `TimescaleMissing` |
| TimescaleDB installed but not in `shared_preload_libraries` | `TimescaleNotPreloaded` |
| The database has a migration this build does not know (a newer Sentinel ran on it) | `DatabaseTooNew` |
| An applied migration's file was edited | `MigrationEdited` |

## Migrations

- Files live in `v2/migrations/`, named `NNNN_lower_snake.sql` (four digits,
  each used once). A unit test checks the naming and numbering.
- Work that goes on side by side takes numbers from separate ranges, so
  there can be gaps, and a lower number can reach a database after a higher
  one. sqlx applies it then; such a migration must not depend on the higher
  one, nor the other way round.
- They are compiled into the binary (`sqlx::migrate!`) and applied once, in
  order; sqlx records each in `_sqlx_migrations` with a checksum.
- **Never edit a migration once it is on the `v2` branch.** Add a new one.
  An edited migration stops every server that already applied it.
- Each file runs in one transaction. TimescaleDB continuous aggregates must
  therefore be created `WITH NO DATA` (and refreshed by a policy).
- All times are `TIMESTAMPTZ`. A test fails if any column in the schema is
  `timestamp without time zone`.
- `col IN (...)` is NULL, not false, when `col` is NULL: add `NOT NULL` or
  `col IS NOT NULL` to CHECKs.

Cargo does not notice a new `.sql` file by itself. If a test runs without
your migration, `touch crates/sentinel-store/src/lib.rs` and build again.

To add one: `ls v2/migrations | tail -1`, take the next number, write the
SQL, add a test in `crates/sentinel-store/tests/`, run `./scripts/test-db.sh`.

## Tables from migration 0001

| Table | What | Notes |
| --- | --- | --- |
| `settings` | Key/value settings, `value` is JSONB | Keys are dotted lower snake case (`smtp.host`). "Env seeds once, stored value wins" comes with task A2 |
| `config_changes` | One row per configuration change, with `before`/`after` JSON | A CHECK ties `action` to which of `before`/`after` is set. Written by the helper from task A4. Kept forever |
| `audit_log` | Tamper-evident audit log | Append-only: a trigger refuses UPDATE, DELETE and TRUNCATE for every role. `prev_hash`/`hash` are 32-byte SHA-256 values; task A4 builds and verifies the chain. Kept forever |

Who did something is stored as a snapshot (`actor_kind`, `actor_id`,
`actor_name`) rather than a foreign key, so history survives when a user or
token is deleted.

## Queries and the `.sqlx/` cache

Use the checked macros (`sqlx::query!`, `query_as!`, `query_scalar!`)
wherever the query text is fixed. They are checked against a real database
when you prepare, and the result is cached in `v2/.sqlx/` (committed), so
normal builds and CI need no database.

After adding or changing a macro query, or a migration that a query uses:

```
./scripts/test-db.sh --prepare
git add .sqlx
```

CI's `sqlx` job runs `cargo sqlx prepare --check` and fails if the cache is
stale. `--prepare` needs sqlx-cli:

```
cargo install sqlx-cli --version 0.9.1 --no-default-features --features postgres,rustls --locked
```

Queries built at run time must go through `sqlx::query` with bind
parameters. sqlx 0.9 only accepts a non-`'static` SQL string wrapped in
`AssertSqlSafe`; use it only for text the code itself built (never for
anything from a user or a device), and say why in a comment.

## Tests

- `cargo test` runs the unit tests; database tests print "skipped" and pass
  when `SENTINEL_TEST_DATABASE_URL` is not set.
- `./scripts/test-db.sh` starts a throwaway TimescaleDB container (Docker),
  runs `cargo test --locked` against it with `SENTINEL_TEST_REQUIRE_DB=1`
  (so a database test can never silently skip), and removes the container.
  Arguments go to `cargo test`: `./scripts/test-db.sh -p sentinel-store`.
- Each database test creates its own database with
  `sentinel_store::testing::TestDb::migrated()` (usable from any crate's
  tests), so tests run in parallel and never see each other's rows. End
  the test with `db.drop_db().await`.
- CI runs the same tests against a TimescaleDB service container.
