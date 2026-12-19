# Services (developer notes)

Code: `crates/sentinel-server/src/services.rs` (`Services`), API
`crates/sentinel-server/src/api/services.rs`, store
`sentinel_store::services`, table `services` (migration 0020; see
`scheduler.md`). Tests: `crates/sentinel-server/tests/services.rs`.
User-facing: `help/services.md`.

## API

| Route | Permission | What |
| --- | --- | --- |
| `GET /api/v2/hosts/{id}/services` | sees the host | Services by name with their latest result (`status`, `null` = PENDING) |
| `POST /api/v2/hosts/{id}/services` | `inventory.edit` on the host | `{name, kind, params}`; 409 on a duplicate name (any case) |
| `GET /api/v2/services/{id}` | sees the host | One service |
| `PUT /api/v2/services/{id}` | `inventory.edit` | `{name, params}` (params replaced whole; kind is fixed) |
| `POST /api/v2/services/{id}/state` | `inventory.edit` | `{state, note}` like hosts |
| `DELETE /api/v2/services/{id}` | `inventory.edit` | 204 |

Params are validated by `probes::check_params` for the kind; errors come
back as 422 with fields `params.<key>` (or `params` when not an object).
Kinds without a probe yet (`http`, `tls`, `dns`, `domain`, `push`) accept
any object until their task adds a parser: D6/D7/D8 must tighten that.

After every change the handler calls `Scheduler::reload` (when running),
so the scheduler sees it at once instead of within 5 s.

## Keyed by name

`check_status`, `problems` and `series` are keyed by (host, service name).
So in one transaction:

- **rename** moves all three (`services::rename_history`), closed problems
  included;
- **pause/disable** closes open problems ("Service paused: note") and
  deletes the `check_status` row (#30);
- **delete** closes open problems ("Service removed"), deletes the
  `check_status` row and the `series` rows (points age out by retention),
  so a later service of the same name starts clean.

## History

`config_changes` object type `service`, before and after as `ServiceView`
without `status` (results are not configuration).
