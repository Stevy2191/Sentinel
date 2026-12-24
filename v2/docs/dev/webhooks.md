# Webhooks out (developer notes, P2-D11)

Events for other systems, apart from alerts: no conditions, no escalation,
no people. `v2/help/webhooks.md` describes the format; changing or removing
a field breaks someone's script, adding one does not.

## How an event travels

1. A row in `problem_events` or `config_changes` fires a database trigger
   (migration 0049). It adds a `webhook_deliveries` row for every webhook
   that wants the event, in the same transaction: no event is lost, and none
   is sent for something that was rolled back.
2. `webhooks::spawn` looks every 2 seconds for webhooks with something due.
   Each gets a task of its own, so a slow one holds up no other.
3. `serve` claims 20 at a time (a lease of 5 minutes), writes the body before
   the first try and keeps it, and sends them one after the other.
4. The outcome goes into the same row, which is the log.

## Failures

`wait` gives the pause after each try. `give_up_at` is a day after the event;
`claim` fails what is older. When the other side is away (no answer, 429,
502 to 504), `hold` pauses the whole webhook and gives the rest of the batch
back without counting a try. A 500 is about one event, so the others go on.
Saving a webhook or testing it ends the pause.

## Security

- Someone limited to some sites can neither see nor change webhooks
  (`alerts::may_manage`): they carry problems and changes from everywhere.
- The address, headers and key are one JSON object sealed for
  `webhook:<id>`. The API shows only the server and the header names.
- As with alert channels (`channels::merge_webhook`), saved headers are never
  sent to another server than the one they were entered for.
- `sentinel_notify::signed` signs as Standard Webhooks does and is tested
  with the example of its specification. Sending goes through `Outbound`: no
  redirects, 10 seconds, secrets cut out of answers.
- Diffs come from `config_changes`, which holds no secrets
  ([audit-log.md](audit-log.md)). `quiet` and scopes do not limit a webhook:
  it sees every host, which is why it needs *Manage settings* and a recent
  MFA code.

## The page

`web/src/pages/Webhooks.tsx` and `web/src/webhooks/`. A new key is held by the
page, not the editor, so it outlives the change of address after saving, and
is gone with its dialog (`feedback/ShownOnce.tsx`). `EVENT_GROUPS` names the
events.

## A new event

A new `kind` in `problem_events` only needs its name in `webhooks::EVENTS`,
`EVENT_GROUPS` in the web app,
the comment on `WebhookInput::events` and the Help article. Another source
needs a trigger like the two in 0049 and a branch in `webhooks::body`.

Tests: `tests/webhooks.rs`, with a stand-in for the other system.
