# Alerts (developer notes, phase 2 D1 to D7)

Code: `migrations/0035_alerts.sql`, `crates/sentinel-store/src/alerts.rs`,
`crates/sentinel-server/src/alerts/` (`mod.rs` the engine, `actions.rs`,
`ack.rs`, `behind.rs`, `media.rs`, `channels.rs`, `message.rs`, `templates.rs`, `email.rs`,
`digest.rs`, `replay.rs`, `deliver.rs`), `api/alerts.rs`. Tests:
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
symptom, suppressed, flapping, waiting, restored, acknowledged (in that order). A step
that is held back stays due, so it is done as soon as the reason is gone.
Conditions are asked again before each step: a problem that became less
severe, or a time period that ended, holds it back in the same way.
`GET /problems/{id}/alerts` shows all of it.

## Who gets it

A step names everyone, groups, whoever of a group is [on call](on-call.md),
or people. Of those, the media that are on, in
their hours, for this severity, on a channel that works; never for an
account that is turned off, and **never about a host outside the person's
scope** (`World::sees`). One message per address and step, however many
actions name it in the same round.

`told` (media with a message that a problem is open) decides the rest: who
hears "still open" instead of the first message, who hears updates and
"resolved". When a problem gets worse, people a finished step did not
concern before are told at once. Those who were told hear "Now Disaster" only when
it is worse than anything they heard about this problem (`told_severities`), so a
value that crosses a level back and forth is one message.

A step can also name a channel itself (`Recipient::Channel`): one that says
where its messages go (`channels::is_shared`). `World::load` adds those as
media with the id `-channel_id` and `user_id` 0, so the engine treats them
like any other. `Everyone` never includes them, no scope or hours apply, and
in `notifications` their `media_id` and `user_id` are NULL.

## What a message says

`message.rs` has the texts Sentinel comes with, the macros and `compose`;
`templates.rs` what administrators changed (`alert_templates`: the channel's
own wins, then the one for every channel). Changed texts are stored, standard
ones are not, so a new version can improve them.

- **Everything is plain text until it is sent.** Each channel escapes for
  its own format (`email.rs`, `sentinel-notify`), so neither templates nor
  values can be markup.
- Values are filled in once and never read as templates. Control characters
  and those that reorder text are removed.
- A line whose macros are all empty is left out.
- Links are not in the text but in `notifications.links`; what the macros
  stood for is in `notifications.macros` (webhook templates use it).
- A new macro needs a line in `MACROS` and in `values`; a test compares them.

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

`links` holds what a channel shows as buttons; `email.rs` adds them and the
"Sent by" line to an email.

## Which hosts it cuts off

`{EVENT.AFFECTED}` names the other hosts an outage cuts off. The first alert
goes out before most of them were checked again, so `behind.rs` follows the
parents instead of asking for their state. Hosts that answered since the
problem began don't count, and each reader gets only those they may see.

## Acknowledge from the message

`ack.rs` adds a link to messages that only one person reads
(`ack::is_private`) while a problem in them is open and not acknowledged.
The token holds the batch, the person and when it expires, signed with a key
made from the master key (`KeyRing::sign`). It is made while sending and
stored nowhere; `notifications.ack_link_used_at` on the first message of the
batch makes it work once. A copied database or backup holds no working link.

- The token is after the `#`, so it is in no log.
- Opening the page changes nothing (`/acknowledge/check`), because mail
  scanners open links. Only the button does.
- No sign-in: the link can only acknowledge the problems of that message.
  The person must still be active, have `problems.act` and see the host. The
  audit entry has `via`.
- A new kind of channel gets no link until `is_private` says so.

## Trying an action

`replay.rs` (`POST /alert-actions/replay`) runs an action from the editor
over one problem: it loads the engine's `World` as of each moment a step was
due, so hours, conditions, scope and channels follow the same rules. It
knows when the problem opened, was acknowledged and closed, and its
downtime; not earlier severities, suppression or flapping. A new rule in the
engine that holds a step back belongs here too.

## Many at once

`store::claim` takes messages by address: everything due for one address
goes out as one batch, `digest::merge` makes one message of it, and the
answer is written down for each. Rows stay single, with `batch_id` for those
that went together, so the log and the timeline say who was told of what.

An address waits `alerts.digest_seconds` after its last message. After
`alerts.storm_messages` in 10 minutes it waits 5 minutes, unless a new
Disaster is among them. Messages that wait are canceled when their problem
closes, so a flood that passes ends in few messages. Webhooks, incident
services (SIGNL4, PagerDuty) and tests are
never merged and never wait. A new channel for machines belongs in the list
in `claim`.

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

## In the web app

`web/src/alerts/`: `MediaCard.tsx` is how a person is reached, on the profile
page and on `pages/UsersMedia.tsx` (someone else's, `user`).
`pages/DeliveryLog.tsx` is the log; `?problem_id=` limits it to one problem.

`pages/Actions.tsx` is the list with `ActionEditor.tsx` beside it; the action
is in the address (`?action=`). `actions.ts` has the types and puts an action
in words. A new kind of condition needs `KINDS`, `emptyCondition` and
`conditionText` there, and a case in `ConditionLine.tsx`; a new kind of step
needs one in `StepLine.tsx`. `ReplayDialog.tsx` sends the action from the
editor, saved or not, to the replay.

`pages/Integrations.tsx` lists the channels; `pages/AlertChannels.tsx` has
`ChannelEditor.tsx` (`?channel=`). A new kind of channel needs an entry in
`CHANNEL_KINDS` (`channels.ts`): its settings, and what people and actions
enter as an address. Secrets are never sent back, so an empty field means
"keep it". `MessageTexts.tsx` edits the texts; its unsaved ones are kept in
the channel's form (`texts.ts`), which saves both. The preview is the plain
text: the page's CSP rightly blocks the styles inside the email.

## Not yet

Acknowledging from the message (D10).
