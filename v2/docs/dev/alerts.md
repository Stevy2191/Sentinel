# Alerts (developer notes, phase 2 D1 and D3 to D5)

Code: `migrations/0035_alerts.sql`, `crates/sentinel-store/src/alerts.rs`,
`crates/sentinel-server/src/alerts/` (`mod.rs` the engine, `actions.rs`,
`media.rs`, `channels.rs`, `message.rs`, `deliver.rs`), `api/alerts.rs`. Tests:
`crates/sentinel-server/tests/alerts.rs`. User-facing: `v2/help/alerts.md`.

## From problem to message

1. `telling::settle` announces a problem ([one outage, one
   alert](one-outage-one-alert.md)). A database trigger sets
   `problems.alert_from` then, and again when an announced problem gets
   worse. It is NULL for problems from before migration 0035, so an update
   announces nothing old.
2. `alerts::tick` (every 5 s) asks `store::work` for problems with
   something to do. For each, in one transaction with the problem row
   locked: an action that matches, is `active_since` before `alert_from` and
   has not looked yet gets a row in `alert_escalations` and one per step in
   `alert_steps`; steps that are due put messages into `notifications`.
3. `alerts::deliver` (its own task, every 5 s) claims messages, sends them
   and writes `delivery_attempts`.

Nothing is kept in memory, so a restart loses nothing. A step that was due
while the server was off is done once, not once per missed time.

## What holds a step back

`alert_pause(problem, time)` in the database: held, downtime, alerts off,
symptom, suppressed, flapping, waiting, acknowledged (in that order). A step
that is held back stays due, so it is done as soon as the reason is gone.
Conditions are asked again before each step: a problem that became less
severe, or a time period that ended, holds it back in the same way.
`GET /problems/{id}/alerts` shows all of it.

## Who gets it

A step names everyone, groups or people. Of those, the media that are on, in
their hours, for this severity, on a channel that works; never for an
account that is turned off, and **never about a host outside the person's
scope** (`World::sees`). One message per address and step, however many
actions name it in the same round.

`told` (media with a message that a problem is open) decides the rest: who
hears "still open" instead of the first message, who hears updates and
"resolved". When a problem gets worse, people a finished step did not
concern before are told at once.

A step can also name a channel itself (`Recipient::Channel`): one that says
where its messages go (`channels::is_shared`). `World::load` adds those as
media with the id `-channel_id` and `user_id` 0, so the engine treats them
like any other. `Everyone` never includes them, no scope or hours apply, and
in `notifications` their `media_id` and `user_id` are NULL.

## The outbox is the log

`notifications` copies every name and has no foreign key to problem, host or
person: who was told outlives them. A row needs no problem (tests, later
reports). `state`: queued, sending, sent, failed, canceled. A claim lasts 3
minutes; a server that stops in the middle sends the message again: rather
twice than never. A message that a problem is open is canceled when it no
longer is, and then nobody hears that it is over either.

How each kind of channel sends is in [alert-channels.md](alert-channels.md).
An answer that will not change by trying again (a bad address, a channel
that was deleted or turned off) fails at once.

`links` holds what a channel shows as buttons. Only email has the link and
the "Sent by" line in its text (`Frame::email`).

## New kinds

Conditions, steps and recipients are JSON with a `kind`, read into the enums
in `actions.rs`. A kind they do not know is refused by the API, and an
action that holds one (after going back a version) is skipped with an error
in the log, never half applied. A new kind needs: the enum, `holds` or the
engine, `Known::condition` or `step` for its checks, `recorded` for the
audit log, and `Uses` if it points at something that can be deleted.

## The timeline

`alert` (`{action, step, times, last_at, people, reason}`) once per step;
repeats bring that entry up to date (`note_again`), so a problem that stays
open for weeks does not fill it. `alert_failed` when a message was given up.
Alerts never quote secrets; what a check says is untrusted text, and
`message::line` keeps it to one line in subjects.

## Not yet

HTML and per-channel templates (D2), digests and the storm guard (D6),
replay (D7), acknowledging from the message (D10).
