# Custom fields (developer notes, phase 3 I3)

Code: `migrations/0082_custom_fields.sql`,
`crates/sentinel-store/src/custom_fields.rs`,
`crates/sentinel-server/src/custom_fields.rs`, `src/api/custom_fields.rs`,
`web/src/fields/`. Tests: `tests/custom_fields.rs`, `probes::tests::dates`,
`web/e2e/custom-fields.changes.spec.ts`. User-facing:
`v2/help/custom-fields.md`.

## Model

- `custom_fields`: name, what it holds (`text`, `choice`, `date`), the hosts it
  is for (`shown_on`) and a date's reminder. `host_custom_fields`: one text
  per host and field; a date is `2027-03-01`, a choice is its name.
- `custom_field_fits(shown_on, kind)` in SQL is the only place that says which
  kinds of hosts a field is for. Values on hosts it no longer fits are kept
  but not shown.
- A choice is renamed by sending `was` with it. All renames happen in one
  statement, so two choices can swap names.
- `PUT /hosts/{id}/custom-fields` changes only the fields it names.

## Reminders are services

A date with a reminder is a service of kind `date` with the params `field_id`,
`date`, `warn_days` and `high_days`. That gives it states, problems, alerts,
downtimes and history without anything new.

- `sync_reminders` compares what there should be with what there is and adds,
  changes or removes services. Call it in the transaction that changes a value,
  a field or a host's kind. It takes `lock_all`; take that **before** locking a
  host.
- The service is found by `field_id`, so a renamed field keeps its history. If
  another service has the name, "(custom field)" is added.
- `services.rs` refuses to add, edit or delete one by hand
  (`ServiceError::FromField`). Pausing is allowed. A clone does not get them.
- `probes::DateLeft` works out the days, in the host's time zone, which the
  scheduler puts into the params (`general.time_zone`). It runs hourly, and at
  once when the date changes (`Plan::sync`).
- Severity: WARNING and CRITICAL, which problems show as Warning and High.

Migration 0082 reads the kinds the CHECK on `services.kind` already has and
adds `date`. A later migration that lists the kinds must include it.

## Not built

Fields in bulk edit, in thresholds rules or in alert messages, and importing
them from a file. They are not part of [earlier versions](config-versions.md),
and do not wait for [review](pending-changes.md).
