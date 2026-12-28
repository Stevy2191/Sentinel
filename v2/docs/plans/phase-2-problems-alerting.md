# Phase 2 build plan: problems and alerting

Status: **done** (2026-12-23 to 2026-12-24). The owner tried it and approved
phase 3; Microsoft sign-in, the Nagios import and the wall on a big screen
are still to be tried on real systems.
The owner's answers are under "The owner's choices". Source of truth for scope:
`v2/docs/plan.md` (phase 2 row, D5, D7, D16, D17) and the phase 2 rows of
`v2/docs/feature-list.md`. The approved page designs are on the owner's
mockup canvas; copies are in `v2/docs/mockups/phase-2/` (see "Page designs"
below).

**Exit criteria (from the plan):** pulling a core uplink sends exactly one
alert, and that alert lists the hosts it suppressed. An unacknowledged
problem escalates at 10 minutes. As in every phase, every phase 2 page has
its Help article, a security review is done, and the owner signs off a
sandbox deploy.

## How to work this plan

Same rules as phase 1 (`phase-1-core-model.md`, "How to work this plan").
The differences:

- Branches are `p2/<task-id>-<short-name>` and PR titles start `P2-XX:`.
- The owner's standing auto-merge rule from phase 1 carries over (confirmed
  2026-12-23): merge when CI is green and the PR is clean, then start the
  next task. Post only milestones and blockers.
- Test installs run the `edge` image, rebuilt on every merge to `main`: every
  merge must work and upgrade safely by itself.
- Migrations: run `ls v2/migrations | tail -1` and take the next free
  number. Two threads may build at once, so claim the number in the PR
  title or in the thread before writing it.

Statuses: `todo`, `in progress (PR #n)`, `done`, `dropped (reason)`.

## What phase 1 already gives us

- `problems` with one open problem per (host, service, trigger) and
  `times_fired`. That covers the "One open problem per cause" and "Alarm
  reduction" rows. Problems are also kept forever already.
- State engine with soft/hard states, flapping and stale handling. It has a
  `suppressed` input, but nothing sets it yet: downtime sets it in this phase.
- Triggers with severities, plus the expression tester.
- SMTP settings and a plain mail sender (invitations and password reset).
- Roles with grants on host groups, the audit log with change history, and
  live updates (`/api/v2/live`) for lists.
- A small Overview (verdict, hosts not up, services in trouble). This
  phase builds the approved full Overview.

## Decisions for this phase (change them here, in a PR, if wrong)

- **New crate `sentinel-notify`.** It holds the channel senders, message
  templates and the delivery worker. Actions, escalation and downtime
  stay in `sentinel-server` (they need the store and the state engine).
- **Outbox, not direct sends.** Every notification is written first to a
  `notifications` table in the same transaction as the problem change that
  caused it. A worker then sends it, retries 3 times with backoff, and
  records each try for the delivery log. A crash never loses an alert or
  sends it twice.
- **Escalation is driven by the database, not by timers in memory.** Each
  open problem's escalation state (`step`, `next_at`) is a row. A ticker
  every 15 s advances due rows. A restart resumes where it left off, which
  keeps the promise in #24.
- **Parents are hand-set in phase 2.** LLDP/CDP and parent scan fill them in
  later (phase 4 and phase 6). A host whose parents are all DOWN becomes
  UNREACHABLE and stays quiet. Its problem is attached as a symptom of the
  parent's problem, and the root's alert lists the symptoms.
- **Situations stay in phase 7.** Phase 2 groups problems by parents and
  dependencies only ("Root cause and symptoms").
- **Default alerting for a small team (D17).** A fresh install has one
  built-in action, "Tell the team": every user with media gets every High
  and Disaster problem by their own media and hours, and the first to
  acknowledge claims it. On-call stays optional and off by default.
- **Secrets.** Channel tokens, SMTP passwords, the Entra client secret and
  the Zoho Desk OAuth tokens are sealed with the existing secret key and never
  returned by the API. They show as "set" or "not set".
- **Outbound webhooks** never follow a redirect to another host and have a
  10 s timeout. A response body is read only up to 64 KiB, for the
  delivery log (threat model, "Before each later phase").
- **Incoming data ports with allow-lists** move to the phase that adds the
  first listener (traps and syslog, phase 7). Until then Sentinel listens
  only on its web port.

## Tasks

### A. Groundwork

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| A0 | Copy the phase 2 page designs from the canvas into `v2/docs/mockups/phase-2/`, with names scrubbed as in phase 1 | none | done |
| A1 | Per-address sign-in limit (threat model findings 4 and 5): failed sign-ins per client address per 10 minutes, then 429 with Retry-After, before any hashing | none | done |
| A2 | API access off by default: a new `api.use` permission; tokens of users without it are refused; existing admins keep it | none | done |
| A3 | Time periods: named periods (business hours, after hours, holidays) with weekly ranges, dates and a time zone; API, audit, `in_period(at)` helper; built-in "Always" and "Business hours" | none | done |
| A5 | Sentinel server's own CPU, memory and disk (owner request, 2026-12-23): the self-monitoring sampler also reads the machine's CPU, memory, load and free disk (from `/proc` and the data folders, which works inside the container) and stores them as metrics on the "sentinel" host; System health gets CPU, Memory and Disk tiles with 24 h sparklines; the same numbers feed the Overview server health tiles (E3); default triggers warn at 80 % disk and are high at 90 % (and when the disk fills in under 7 days at the current rate), plus memory over 90 % for 10 minutes | none | done |
| A4 | User groups: groups of users (Network team, Server team, Management) that actions and on-call target; API, audit; shown under Admin > Users and roles | none | done |

### B. Problems

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| B1 | Problem timeline: a `problem_events` table (opened, value or severity change, notification sent or failed, ack, unack, comment, escalation step, closed); existing problems get an "opened" event; API `GET /problems/{id}/events` | none | done |
| B2 | Acknowledge and unacknowledge with a comment: sticky (until OK) or until the next state change, optional "stop escalation", who and when; comments on problems, hosts and services | B1 | done |
| B3 | Manual close (only where the trigger allows it), change severity with a reason, suppress until a time, ticket number with link | B1 | done |
| B4 | Problems API: list with filters (state, severity, site, folder, tag, host group, acked, in downtime, text) and paging, live updates, bulk acknowledge, comment and close, durations (time to acknowledge and to resolve) | B2, B3 | done |
| B5 | Keep a host's outage history after the host is deleted (owner's choice, 2026-12-23): problems, their timeline and who was told stay, under the host's and service's old names; open problems close with a note; deleted hosts stay out of live lists and counts; a new host with the same name starts fresh; people limited to sites still see only theirs; the delete dialog says so | B4 | done |

### C. Downtime and dependencies

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| C1 | Scheduled downtime on hosts, services, folders, tags or host groups (start, end, reason, author); sets `suppressed` in the state engine; problems opened in downtime are marked and left out of SLA; a problem still open when downtime ends alerts then (#23) | B1 | done |
| C2 | Recurring downtime: daily, weekly, or monthly by weekday ("2nd Tuesday 22:00 to 02:00") in a chosen time zone, across daylight saving changes (#77) | C1 | done |
| C3 | Host parents (hand-set, several allowed, no loops): all parents DOWN makes the host UNREACHABLE and quiet; the problem links to the root problem as a symptom | B1 | done |
| C4 | Service dependencies ("if A is CRITICAL, don't alert for B", #73), and alerts-off hosts (checked, counted for SLA, can be a parent, never notify) | C3 | done |

### D. Alerting engine

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| D1 | `sentinel-notify` crate and the outbox: `notifications` and `delivery_attempts` tables, a worker with 3 retries and backoff, delivery log API; the Email channel reuses the SMTP settings | B1 | done |
| D2 | Message templates per channel and event (problem, recovery, update) with macros (`{HOST.NAME}`, `{EVENT.SEVERITY}`, `{ITEM.VALUE}`, `{EVENT.DURATION}`, ack link), live preview, safe escaping per channel (HTML, Markdown, plain) | D1 | done (ack link: D10) |
| D3 | User media: each person's media entries (email address, phone, Teams or Webex address, ntfy topic) with a severity filter and active hours (a time period); profile API; the UI says "media", never "medium" | D1, A3 | done |
| D4 | Actions: conditions (severity, site, folder, host group, tag, host, service, problem name, time period, acked, in downtime) combined with and/or or a formula; the built-in "Tell the team" action | D3, A4, C1 | done |
| D5 | Operations and escalation steps (from and to step, step length, stop when acknowledged); recovery and update operations; pause during downtime and for symptoms; database-driven escalation that survives restarts | D4, C4 | done |
| D6 | Batching and storm guard: a digest per channel every N seconds (default 10); over X alerts in Y minutes collapses into one summary | D5 | done |
| D7 | Test and replay: test a channel; replay an action against a past problem to see who would have been told, and when | D5 | done |
| D8 | Channels, set 1: Microsoft Teams, Webex messaging, ntfy, email-to-text, generic webhook with a JSON template; settings, sealed secrets and test (see choice 1) | D2 | done |
| D9 | Channels, set 2 (owner, 2026-12-24): Slack, Discord, SIGNL4, SMS by Twilio, Telnyx or Plivo, Pushover, Apprise (through an Apprise API server the admin runs), Gotify and PagerDuty (see choice 1) | D8 | done |
| D10 | Acknowledge from the message: a signed, one-use, expiring ack link in email, Teams and Slack (with MFA if the session is old); Webex "ack" reply | D5, D8 | done for email, Webex and ntfy with a token. Without a sign-in, instead of "MFA if the session is old": the link can only acknowledge, once, within 24 hours. Shared channels (Teams, Slack) open the problem instead, since the link must say who; a Webex reply needs an address Webex can reach, so it waits |
| D11 | Webhooks out: problem and change events to any URL, signed with HMAC, with retries and the delivery log | D1 | done |
| D12 | Self-monitoring alert: Sentinel pings an outside dead-man's switch (a URL you choose, such as healthchecks.io or your own) so someone notices when Sentinel itself goes down | D1 | done |
| D13 | Ticketing connector layer (vendor-neutral, ticket ids kept per problem), with Zoho Desk as the first connector (Zoho Desk API with OAuth): open one ticket per problem, route it to a department and assignee from host tags, update, close and reopen; assign, comment and close in Zoho Desk come back by webhook. PRISM follows in phase 8 on the same layer (owner, 2026-12-23) | D5 | done, and tried on a real desk. Categories and other fields are filled in on every ticket or by rule. High and Disaster tickets wait for a person to say what fixed it (owner, 2026-12-24). Sentinel asks Zoho every few minutes instead of a webhook, so Zoho need not reach it; an assignment there shows on the problem but does not acknowledge it |

### E. Pages

| ID | Task | Design | Needs | Status |
| --- | --- | --- | --- | --- |
| E1 | Problems page: fills the page height; columns include "Started" and "Times fired"; filters, saved views, bulk actions, live | Problems | B4 | done |
| E2 | Problem detail: one layout with a type-specific chart and evidence, timeline, actions run, suppressed dependents, ack and comments, Quick actions (Check now, Ping, Traceroute), runbook link | Problem detail (switch down, disk full, uplink busy, HA failover) | E1, C3 | done |
| E3 | Overview, approved version: verdict banner with totals, full-width Active problems (capped, scrolls), Problems in the last 24 h, Noisiest in the last 7 days, Sentinel server health tiles (CPU, memory and disk from A5); Availability by category. Since then the server health tiles made way for Planned downtime and Recently fixed (owner request, 2026-12-24); System health has them | Overview (Main) | E1, A5 | done |
| E4 | Downtimes page: active, scheduled and recurring; calendar of past and upcoming downtime (also covers the "Change and maintenance calendar" Should row) | Downtimes | C2 | done |
| E5 | Actions page: list, editor with conditions, steps and operations, plain-words summary, test and replay | Actions | D5, D7 | done |
| E6 | Integrations > Alert channels: "Alerting: how messages reach people", channel setup and message template with live preview, test button | Integrations, Alert channels editor | D2, D8 | done |
| E7 | Media on the profile page and under Users and media; time periods and user groups editors | Profile, Users and roles | D3, A3, A4 | done |
| E8 | Delivery log page: every send with action, step, channel, recipient, outcome and error | Delivery log | D1 | done |
| E9 | Getting started: the "Set up alerts" step, and first-run setup step 4 (alerts) | First-run setup | D4, E6 | done |
| E10 | Surveillance (TV wall) dashboard, built in: sites or groups by category (Network, Servers, Power, Websites), worst state per cell; TV mode | Dashboards: Surveillance | E3 | done |
| E11 | Keyboard: `a` acknowledge, `d` downtime, `c` comment, `j`/`k` to move in lists (Should) | none | E2 | done |

### F. Sign-in, configuration safety, Help

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| F1 | Sign in with Microsoft (Entra ID, OIDC with PKCE, state and nonce): the button shows only when configured; roles from Entra groups; MFA comes from Microsoft; local accounts keep working (see choice 4) | A1 | done |
| F2 | Config snapshots with rollback: every settings change is saved, and an admin can restore an earlier snapshot (MFA, audit); covers folders, rules, tags, actions and channels | D5 | done |
| F3 | Pending changes (Should): big edits (bulk, imports, rule changes) are staged, shown as a diff, then activated together; optional "review every change" mode, off by default | F2 | done |
| F4 | Your own Help articles: admins write Markdown runbooks with images (sanitized), private to the install and included in backups; runbook links from services, rules and profiles to a problem | E2 | done; profiles come with phase 3 |

### G. Nagios move

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| G1 | Nagios import: parse a Nagios configuration (hosts, host groups, services, commands, contacts, time periods, dependencies); a review screen shows what mapped cleanly, what needs a decision and what didn't carry over, and nothing is saved until you confirm | C4, D4, A3 | done |
| G2 | Side-by-side run: for a set period, list every disagreement (Nagios alerted and Sentinel didn't, or the other way round) so Nagios can be retired with confidence (see choice 3) | G1, D5 | done |

### H. Finish

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| H1 | Exit test: a synthetic core switch with 40 children; pulling its uplink sends exactly one alert listing the suppressed hosts; an unacknowledged problem escalates at 10 minutes; the alert storm guard holds at 500 problems in one minute | D6, C4 | done: `tests/alerts.rs`, `a_pulled_uplink_is_one_alert_and_goes_up_after_ten_minutes` and `a_flood_arrives_as_a_few_messages` |
| H2 | Phase security review: update the threat model (channels, webhooks, ack links, Entra, Zoho Desk, script operations), `npm audit`, review sealed secrets | all | done: `docs/dev/threat-model.md`, "H2 review results". Script operations were not built |
| H3 | Owner sign-off: walk through every phase 2 page in the homelab; update the "Phases" line in `v2/CLAUDE.md` | H1, H2 | done, except for what the status above lists |

## Order and parallel work

Suggested order: A, then B, then C, then D1 to D5, with the pages following
their API (E1 after B4, and so on). Two threads can work at once, as in
phase 1: one builds the backend (A to D, F, G, H) and one builds the pages
(E). The first usable milestone is **B4 + C1 + D5 + E1 + E2**, which gives
problems you can acknowledge, downtime, and email alerts with escalation.
That is enough to start a side-by-side run with Nagios early.

## Page designs for this phase

Locked by the owner on 2026-12-09 and 2026-12-10. Build to these. They also
show things from later phases (situations, traps, flows, SNMP and agent
actions, business services): leave those out until their phase, without
leaving holes in the layout. Explanatory lines in a design are notes for the
builder, not text for the page: the owner wants pages without filler.

| Page | Design | Help article |
| --- | --- | --- |
| Overview | [overview.png](../mockups/phase-2/overview.png) | overview.md (update) |
| Problems | [problems.png](../mockups/phase-2/problems.png) | problems.md |
| Problem detail | [switch down](../mockups/phase-2/problem-switch-down.png), [disk full](../mockups/phase-2/problem-disk-full.png), [uplink busy](../mockups/phase-2/problem-uplink-busy.png), [HA failover](../mockups/phase-2/problem-ha-failover.png) | problem-detail.md |
| Downtimes | [downtimes.png](../mockups/phase-2/downtimes.png) | downtime.md |
| Actions | [actions.png](../mockups/phase-2/actions.png) | actions.md |
| Alert channels | [integrations.png](../mockups/phase-2/integrations.png), [alert-channel.png](../mockups/phase-2/alert-channel.png) | alert-channels.md |
| Media, time periods, user groups | [users-and-media.png](../mockups/phase-2/users-and-media.png), [profile.png](../mockups/phase-2/profile.png), [users.png](../mockups/phase-2/users.png) | your-media.md, time-periods.md |
| On-call (if chosen) | [on-call.png](../mockups/phase-2/on-call.png) | on-call.md |
| Delivery log | [delivery-log.png](../mockups/phase-2/delivery-log.png) | delivery-log.md |
| Surveillance dashboard | [surveillance.png](../mockups/phase-2/surveillance.png), [dashboards.png](../mockups/phase-2/dashboards.png) | tv-wall.md |
| Sign in with Microsoft | [auth.png](../mockups/phase-2/auth.png), [login.png](../mockups/phase-2/login.png) | sign-in-with-microsoft.md |
| First-run setup, step 4 | [setup.png](../mockups/phase-2/setup.png) | first-run-setup.md (update) |
| Nagios import | Nagios import (from Add host) | moving-from-nagios.md |

## Should and Could items (after the Musts, if time allows)

Flexible downtime, change severity, suppress, ticket link, ack from the
message, keyboard shortcuts, pending changes and on-call rotations are
**Should** rows. They are listed in the task table so they are not lost,
but they can slip to phase 3 without blocking the exit test.

## The owner's choices

Settled on 2026-12-23.

1. **Alert channels:** email, Teams, Webex (messages and spaces, no calls),
   ntfy, SMS by email gateway and webhook first (D8); then Slack, Discord, SIGNL4,
   real SMS through more than one provider, Pushover, Apprise, Gotify and
   PagerDuty (D9). Every one is optional. US carriers are closing their email
   gateways, so those are not the answer for texts. Not Opsgenie, which shuts
   down in April 2027. Telegram, Matrix and Signal are reached
   through Apprise (owner, 2026-12-24).
2. **Phone calls:** later; they need a paid voice provider.
3. **Nagios side by side:** read Nagios's `nagios.log`. Imported plugin
   checks wait for the agent (phase 5).
4. **Sign in with Microsoft:** test in a free developer tenant first, then
   the work tenant.
5. **Ticketing (D13):** Zoho Desk first, the desk in use today; PRISM
   moves to phase 8, once it is in production (owner, 2026-12-23). Still
   needed when D13 starts: a Zoho Desk test portal or department, and which
   department and assignee each tag routes to.
6. **"Run a script" operations:** administrators only, scripts only from one
   folder on the server (`/etc/sentinel/scripts`), off by default, every run
   audited.
7. **Default escalation:** "Tell the team" repeats every 30 minutes until
   someone acknowledges, for High and Disaster only.

## Notes for later tasks

- **A5:** migration 0030. `machine.rs` reads the machine; `GET
  /system/health/history` gives the last 24 hours for tiles (E3 can use it,
  but it needs Manage settings).
- **B1 to B4:** migration 0031, `docs/dev/problems.md`. All actions are
  `POST /problems/actions`. `shown_severity` is what alerts must use;
  `suppressed_until` and `acked_at` decide who is told (D5).
- **C1:** migration 0032, `docs/dev/downtime.md`. `downtime_at(host,
  service, time)` answers every question about downtime, also for SLA.
- **C2:** migration 0045, same notes. A series makes ordinary `downtimes`
  rows a week ahead, so alerts and reports need nothing new. The Downtimes
  page still needs a form for series, the calendar and the 30-day summary.
- **C3:** migration 0033, `docs/dev/one-outage-one-alert.md`.
  `telling::settle` is the only place that sets `problems.announced`; what
  it returns is what D1 has to send. Services of a host that is down are
  symptoms too.
- **C4:** same migration and notes. Before repeating or escalating, D5 must
  check `root_id`, `downtime_at` and `hosts.alerts`. Pages to set parents,
  dependencies and alerts off are still to come.
- **A3, A4:** migration 0034, `docs/dev/time-periods-and-groups.md`.
  `in_time_period(id, time)` in the database, `time_periods::contains` in
  Rust. "After hours" is built in too, as the opposite of business hours.
  Refer to periods and groups with `ON DELETE RESTRICT`.
- **D1, D3, D4, D5:** migration 0035, `docs/dev/alerts.md`. Senders
  for new channels go into `alerts/deliver.rs`, new kinds of steps (ticket,
  script) into `alerts/actions.rs`. Steps start after some minutes and
  repeat by themselves, instead of "from step to step".
- **D8:** `docs/dev/alert-channels.md`. `Channel::send` takes plain text and
  escapes it itself, so D2 must not escape; links go in `Message.links`.
  `Outbound` is the only way out for new integrations (no redirects, 10 s,
  64 KiB, secrets hidden from the log).
- **B5:** migration 0036, `docs/dev/problems.md`. Reports about the past must
  join `problem_hosts`, not `hosts`. Uptime needs the host itself, so it is
  only there for hosts that still exist.
- **D13:** migration 0055, `docs/dev/ticketing.md`. The first tests against a
  real desk use subjects that start with "[Sentinel test]". Tickets have a
  table of their own, so phase 5 can open some that are not about a problem.
- **F1:** migration 0040, `docs/dev/microsoft-sign-in.md`. Tested against a
  stand-in; a try against a real test tenant is still to come. Access of
  Microsoft accounts comes from `microsoft_groups` alone.
- **A2:** no migration: administrators hold every permission, and no other
  role gets `api.use` by itself. It replaces the earlier rule that anyone
  who could change something could have tokens.
- **G1:** migration 0050 (`nagios_links`: which host or service each Nagios
  name became, for G2), crate `sentinel-nagios`, `docs/dev/nagios-import.md`.
  SNMP checks and plugins are reported as waiting; add what phases 3 and 5
  bring in `nagios/checks.rs`.
- **G2:** no migration; the log is read and compared in one request, nothing
  is kept. Rules in `docs/dev/nagios-import.md`.
- **D2:** migration 0037. `notifications` has `kind`, `severity`, `links` and
  `macros` for the channels' `Message`; `why` is the macro `ALERT.WHY`.
  Texts: `GET/PUT/DELETE /alert-templates`, and `/preview` (E6).
- **D7:** `POST /alert-actions/replay` takes the action as it is in the
  editor and a problem id (E5). Testing one person's address is
  `/media/{id}/test`.
- **D6:** migration 0038. `store::claim` decides what goes out together and
  when; `LogEntry.together` for the delivery log page.
- **D10:** migration 0039, `docs/dev/alerts.md`. `KeyRing::sign` and
  `verify` are there for anything else that needs a signature (D11 uses the
  webhook's own secret instead). A channel for one person gets the link
  when `ack::is_private` allows it.
- **F4:** migration 0060, `docs/dev/help.md`. Device profiles (phase 3) can
  give a runbook through the inherited setting `help.runbook`.
  Articles are not part of the versions of F2.
- **F2:** migration 0061, `docs/dev/config-versions.md`. The document is the
  format for config as code (phase 3). The `..._in` functions of folders,
  rules, tags, host groups, time periods and alerting take a connection, so
  F3 can do several changes in one transaction and try them out first.
- **F3:** migration 0062, `docs/dev/pending-changes.md`. Something new that
  should be able to wait needs an `Op` and one call of `hold` in its handler.
  Rules and bulk edits use it; imports from Nagios have a review of their
  own. Changes of a single host never wait, also not with "review every
  change". Assistants (phase 6) leave their proposals here: what was not left
  by a person needs the second step to activate.
- **H2:** `docs/dev/threat-model.md`. Use `Caller::require_all_sites` for
  whatever covers every site. A new endpoint without a sign-in fails
  `tests/api.rs` until it is listed there. An action that opens something
  for another person goes through `Roles::may_change`.
