# Database requirements

Sentinel stores everything (settings, hosts, history and metrics) in one
PostgreSQL database with the TimescaleDB extension. The Docker Compose
install sets this up for you; read on if you run your own database.

## What you need

- PostgreSQL 16 with TimescaleDB 2.x installed.
- `timescaledb` listed in `shared_preload_libraries` in `postgresql.conf`
  (restart PostgreSQL after changing it).
- An empty database and a user that owns it, for example:

  ```
  CREATE USER sentinel WITH PASSWORD 'choose-a-long-password';
  CREATE DATABASE sentinel OWNER sentinel;
  ```

  The first start installs the TimescaleDB extension in that database. If
  your user may not create extensions, run `CREATE EXTENSION timescaledb;`
  in the database once as a superuser.

## Pointing Sentinel at it

Set `SENTINEL_DATABASE_URL` before starting the server:

```
SENTINEL_DATABASE_URL=postgres://sentinel:PASSWORD@db.example.org:5432/sentinel
```

Add `?sslmode=require` when the database is on another machine.

A password with `/`, `@`, `:`, `#` or `%` in it would need escaping inside
the URL. Leave it out of the URL instead and set it on its own; then any
characters work:

```
SENTINEL_DATABASE_URL=postgres://sentinel@db.example.org:5432/sentinel
SENTINEL_DATABASE_PASSWORD=your password here
```

On every start, Sentinel waits up to a minute for the database, brings its
tables up to date, and only then accepts connections. The password in the
URL is never written to the log.

## When the server will not start

| Message in the log | What to do |
| --- | --- |
| `SENTINEL_DATABASE_URL is not set` | Set it as shown above |
| `could not connect to the database` | Check the host, port, password and firewall |
| `TimescaleDB is not installed` | Install TimescaleDB for PostgreSQL 16, or use the `timescale/timescaledb` image |
| `TimescaleDB is installed but not loaded` | Add `timescaledb` to `shared_preload_libraries` and restart PostgreSQL |
| `upgraded by a newer Sentinel` | You started an older version on a database a newer one already upgraded. Run the newer version, or [go back to the version before](restore.md#go-back-to-the-version-before-an-update) |
| `was changed after it was applied` | The build is broken. Do not use it; report it |
