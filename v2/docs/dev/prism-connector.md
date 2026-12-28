# PRISM ticketing connector (contract, not built yet)

PRISM is the owner's own ticketing system. Sentinel gets a built-in
connector for it (decision D16, vendor-neutral ticketing), so a problem
opens a ticket and the ticket closes by itself when the problem resolves.
This file is the contract both sides build to: Sentinel's side arrives in
phase 8 (Zoho Desk is the first connector, in phase 2; owner, 2026-12-23), on the same connector layer as actions ("open or update a ticket"), and PRISM's side is built
in PRISM. Change the contract here first, then in both systems.

## What happens

1. A problem passes an action's conditions (for example: severity high,
   not in downtime, still open after 5 minutes). The action's operation
   "Open a ticket in PRISM" sends **create**.
2. Updates to the problem (acknowledged, comment, severity change) are
   sent as **updates** to the same ticket.
3. When the problem resolves, Sentinel sends **resolve**; PRISM closes the
   ticket (or moves it to its own "resolved, waiting to close" state, as
   PRISM's settings say).
4. If the same problem comes back within the action's reopen window
   (default 30 minutes), Sentinel sends **reopen** instead of a new
   ticket, so a flapping link does not flood the desk.
5. PRISM tells Sentinel when someone assigns, comments on or closes the
   ticket (**events**). Assigning acknowledges the problem in Sentinel.
   Closing a ticket while the problem is still open does **not** close
   the problem (monitoring decides that); Sentinel notes it on the problem.

One ticket per problem. The ticket number and link show on the problem.

## Sentinel calls PRISM

Base URL and API key are set in Sentinel under Configure > Integrations >
PRISM. The key is stored as a Sentinel secret (never in the database in
clear). HTTPS only; Sentinel checks PRISM's certificate (a private CA can
be added).

Every request: `Authorization: Bearer <key>`, `Content-Type:
application/json`, `Idempotency-Key: <problem_id>:<kind>:<sequence>`.
PRISM must treat a repeated idempotency key as the same request and
answer as it did the first time: Sentinel retries until it gets a 2xx or
a 4xx (with backoff for up to 24 hours, from a queue that survives
restarts), so nothing is lost while PRISM is down.

| Call | Request | PRISM answers |
| --- | --- | --- |
| Create | `POST /api/sentinel/tickets` with the body below | `201 {"ticket_id": "...", "url": "https://..."}`; if a ticket already exists for `problem_id`, `200` with that ticket |
| Update | `POST /api/sentinel/tickets/{ticket_id}/updates` with `{problem_id, kind: "acknowledged" \| "comment" \| "severity", text, by, at}` | `204` |
| Resolve | `POST /api/sentinel/tickets/{ticket_id}/resolve` with `{problem_id, resolved_at, duration_seconds, text}` | `204` |
| Reopen | `POST /api/sentinel/tickets/{ticket_id}/reopen` with `{problem_id, at, text}` | `204`; `409` if the ticket can no longer be reopened (Sentinel then sends a new create) |
| Test | `GET /api/sentinel/ping` | `200` (the "Test connection" button) |

Create body:

```json
{
  "problem_id": "s2-48213",
  "title": "core-sw-01: Gi1/0/48 uplink down",
  "severity": "high",
  "started_at": "2027-03-02T14:05:11Z",
  "team": "network",
  "host": {
    "id": 12, "name": "core-sw-01", "address": "10.20.0.2",
    "site": "HQ", "folder": ["HQ", "Server room"],
    "tags": {"Role": "core", "Category": "Network"}
  },
  "service": "Interface Gi1/0/48",
  "details": "Operational status down (admin up) since 14:05.",
  "link": "https://sentinel.example.org/problems/48213"
}
```

`severity` is one of `info`, `warning`, `average`, `high`, `disaster`.
`team` comes from the action's routing by host tags (D16: Network to the
network team, Servers to the systems team, else the help desk); PRISM maps
it to a queue. All text is plain text and comes partly from devices, so
PRISM must escape it when showing it (never render it as HTML).

## PRISM calls Sentinel

PRISM posts events to `POST /api/v2/integrations/prism/events` on Sentinel:

```json
{"ticket_id": "PR-1043", "problem_id": "s2-48213",
 "event": "assigned", "by": "J. Rivera", "text": "", "at": "2027-03-02T14:09:40Z"}
```

`event` is one of `assigned`, `comment`, `closed`, `reopened`.

Signed, not just authenticated: `X-Prism-Timestamp: <unix seconds>` and
`X-Prism-Signature: sha256=<hex HMAC-SHA256 of "<timestamp>.<raw body>">`
with a shared secret shown once when the integration is set up. Sentinel
refuses a bad signature or a timestamp more than 5 minutes off, ignores
repeats, and audits every event. Sentinel answers `204` (or `404` for an
unknown problem).

## Not decided yet

- Whether a ticket can be opened by hand from a problem page (a button)
  as well as by actions. Likely yes, needing `problems.act` on that host.
- Whether PRISM may push maintenance windows to Sentinel as downtimes
  (the "change calendar" feature, phase 8).
