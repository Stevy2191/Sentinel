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
`push` has no probe yet and accepts any object until D8 adds its settings.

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

## Secrets (D6c)

`services.secrets` (migration 0021) is a JSON object field -> sealed
base64 (`KeyRing::seal_str`), context `service:<id>:<field>`
(`probes::secret_context`), so a value copied to another service or
field fails to open. Only `http` services have secrets today
(`probes::HTTP_SECRETS`: `password`, `token`, `client_key`).

- API: `ServiceInput.secrets` / `ServiceUpdate.secrets` are write-only
  `{field: "value" | null}`; a field not mentioned is kept. `ServiceView`
  has `secrets_set` (names only). The input types have a hand-written
  `Debug` that prints field names only.
- Checks (`Services::apply_secrets`): every secret the settings need
  (`HttpParams::secrets_needed`) must be set after the change; a client
  certificate must match its key (`http::check_identity`, which opens the
  stored key when only the certificate changes). Errors are
  `secrets.<field>`.
- A stored `password` or `token` stays with its server (`check_server`,
  P2-H2): when the origin of the address changes, a needed one has to be
  sent again (`secrets.<field>`), and one that is no longer used is
  removed.
- Create seals after the insert (the id is part of the context), in the
  same transaction.
- History: `before`/`after` carry `secrets_set`; `after` also gets
  `secrets_changed: [{field, change: set|removed}]`. Never a value or the
  sealed text.
- The scheduler loads the sealed values into `CheckSpec.secrets`; the
  `Http` probe opens only what its settings use, into `Zeroizing`
  strings, per check. A value that won't open is UNKNOWN ("enter it
  again"), not CRITICAL.
- Phase 3 credentials (shared, reusable) can later add a `credential_id`
  setting next to these per-service secrets.
