# Audit log and change history (developer notes)

Code: `crates/sentinel-store/src/audit.rs`, migration
`migrations/0002_audit_chain.sql`. Tests: `crates/sentinel-store/tests/audit.rs`,
`crates/sentinel-server/tests/settings.rs`. Admin article: `v2/help/audit-log.md`.

## The rule: every write path records itself

Any code that changes configuration calls `record_change` **on the same
transaction** as the change:

```rust
let mut tx = store.pool().begin().await?;
let before = /* SELECT ... FOR UPDATE */;
/* make the change */
record_change(&mut tx, &actor, &origin, &Change {
    object_type: "host", object_id: &id.to_string(),
    action: ChangeAction::Update,
    before: Some(before_json), after: Some(after_json),
}).await?;
tx.commit().await?;
```

- It writes a `config_changes` row (before, after, diff, request id) and an
  audit entry `<object_type>.<action>` that points at it (`detail.change_id`).
  They commit or roll back with the change itself.
- An `Update` whose before and after are equal records nothing.
- Lock the row you read as "before" (`FOR UPDATE`) so two writers cannot
  record the same starting point. `Settings::write` is the reference.
- Other auditable events (sign-in, failed sign-in, secret use, device
  actions, refusals) use `audit(conn, actor, origin, &AuditEvent { .. })`
  with `Outcome::Success`, `Failure` or `Denied`. Record failures and
  denials too; they are what an investigation needs.
- `Actor` is a snapshot (kind, id, name at the time), not a foreign key.
  `Origin` carries the client IP (after trusted-proxy handling, A5) and the
  request id. Environment seeds use `Actor::system("env")`, startup checks
  `Actor::system("startup")`.

## Secrets never reach the history

- `before`, `after` and audit `detail` go through `redact`: the value of any
  key containing password, passphrase, secret, token, apikey, privatekey,
  sealed, community, authkey, privkey or recoverycodes (case, `_` and `-`
  ignored) becomes `"[redacted]"` at any depth; `null` stays `null`.
- The diff is computed on the real values and then redacted
  (`redacted_diff`), so a changed password shows as a changed path with
  `"[redacted]"` on both sides: the history says *that* it changed, never
  *to what*.
- Still: don't pass secrets in. Redaction is a safety net, not the plan.
  If a new secret field has another name, add it to `SECRET_KEYS`.

## The diff

`diff(before, after)` compares objects key by key (nested paths joined with
`.`) and anything else, arrays included, as a whole. Output:
`[{"path": "interval", "before": 60, "after": 30}, ...]`, sorted by path,
missing keys as `null`. Stored in `config_changes.diff` for the History
views.

## Reading it: the API and the page

`crates/sentinel-server/src/api/audit.rs`: `GET /api/v2/audit` (newest
first; `before` = the last `seq` for the next page), `GET .../export.csv`
(recorded as `audit.export`) and `POST .../verify`. All need `audit.view`
**without a site limit**: entries are not tied to folders, so they cannot be
filtered to a scope. The page is `web/src/pages/Audit.tsx`, with the wording
in `web/src/audit/audit.ts` (actions and objects) and `details.ts` (what
changed or was noted).

Entries cannot be rewritten, so wording is only ever improved when they are
shown. For ids in an entry, the list adds `names` (`{"folder:6": "Services"}`)
with the name the object had at that time: from `config_changes`, else its
name now. `audit::names` finds the ids by their key (`folder_id`, `scope`,
`role_ids`...); add new keys to `mentioned_in`. Better still, record the name
in `detail` or a view with names, as `folder_path` does. The CSV export has
the raw entry.

**A new kind of action** (the part before the first dot) must be added to
`actions()` in `api/audit.rs`, or the page's "About" filter misses it; a
unit test reads the source and fails when one is missing. Give it words in
`ACTIONS` or `OBJECTS` in `audit.ts`, and its detail a case in `notes()` in
`details.ts`; without them it shows its raw names.

## The hash chain (tamper evidence)

- A `BEFORE INSERT` trigger on `audit_log` (migration 0002) takes an
  advisory transaction lock, reads the newest row, and sets
  `chain_seq` = previous + 1, `prev_hash` = previous hash (32 zero bytes
  for the first), `at` = `clock_timestamp()` (clients cannot backdate) and
  `hash` = SHA-256(`prev_hash` || `audit_log_canonical(row)`). Whatever
  the client sends for those columns is ignored.
- `audit_log_canonical` is the row as jsonb text (fixed key order), with
  `at` in UTC to the microsecond and a format version `v: 1`. **If a column
  is added to `audit_log`, add it to the canonical form in a new migration
  and bump `v`** (old rows keep verifying with their version's fields).
- `chain_seq` exists because identity ids are assigned before the lock, so
  ids can commit out of order; the chain follows `chain_seq`.
- That lock is held until the end of the transaction, so it must be the
  last one a transaction takes. Lock what you change first and record at
  the end. Work that records in between (the Nagios import, going back to a
  version) calls `sentinel_store::locks::configuration` before its first
  entry; a new configuration lock belongs in there too. Otherwise two
  changes can wait for each other and PostgreSQL ends one of them.
- `audit_log_verify()` walks the chain and returns the first break:
  `gap` (a row is missing), `link` (a row does not follow the one before:
  an earlier row was rewritten with a recomputed hash) or `hash` (the row
  was changed). `Store::verify_audit_chain()` wraps it;
  `sentinel-server verify-audit-log` runs it from the command line.
- Migration 0001's trigger refuses UPDATE, DELETE and TRUNCATE. The chain
  is the second line: it shows tampering by someone who bypassed that
  (a database superuser).
- **Limit:** someone who can rewrite every row from the change onward, or
  cut off the newest rows, leaves a valid chain. The defense is to note the
  head (`audit_chain_head()`: count and newest hash) somewhere else: the
  SIEM/syslog forwarding planned in the security design, or a printout.
  Serializing writers costs little at Sentinel's scale (audit writes are
  rare compared with metrics).
