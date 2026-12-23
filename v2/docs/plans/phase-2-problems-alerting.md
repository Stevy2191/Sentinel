# Phase 2 build plan: problems and alerting

Status: **draft for the owner's review** (written 2026-12-23). Building waits
until the owner has tried phase 1 (task G4 of the phase 1 plan) and answered
the questions under "Choices for the owner". Source of truth for scope:
`v2/docs/plan.md` (phase 2 row, D5, D7, D16, D17) and the phase 2 rows of
`v2/docs/feature-list.md`. The approved page designs are on the owner's
mockup canvas (pages named in "Page designs" below). Task A0 copies them into
`v2/docs/mockups/phase-2/` the way phase 1's were.

**Exit criteria (from the plan):** pulling a core uplink sends exactly one
alert, and that alert lists the hosts it suppressed. An unacknowledged
problem escalates at 10 minutes. As in every phase, every phase 2 page has
its Help article, a security review is done, and the owner signs off a
sandbox deploy.

## How to work this plan

Same rules as phase 1 (`phase-1-core-model.md`, "How to work this plan").
The differences:

- Branches are `p2/<task-id>-<short-name>` and PR titles start `P2-XX:`.
- The owner's standing auto-merge rule from phase 1 (merge when CI is green
  and the PR is clean, then start the next task) carries over only if the
  owner says so again for phase 2. Until then, ask before merging.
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
| A0 | Copy the phase 2 page designs from the canvas into `v2/docs/mockups/phase-2/`, with names scrubbed as in phase 1 | none | todo |
| A1 | Per-address sign-in limit (threat model findings 4 and 5): failed sign-ins per client address per 10 minutes, then 429 with Retry-After, before any hashing | none | todo |
| A2 | API access off by default: a new `api.use` permission; tokens of users without it are refused; existing admins keep it | none | todo |
| A3 | Time periods: named periods (business hours, after hours, holidays) with weekly ranges, dates and a time zone; API, audit, `in_period(at)` helper; built-in "Always" and "Business hours" | none | todo |
| A5 | Sentinel server's own CPU, memory and disk (owner request, 2026-12-23): the self-monitoring sampler also reads the machine's CPU, memory, load and free disk (from `/proc` and the data folders, which works inside the container) and stores them as metrics on the "sentinel" host; System health gets CPU, Memory and Disk tiles with 24 h sparklines; the same numbers feed the Overview server health tiles (E3); default triggers warn at 80 % disk and are high at 90 % (and when the disk fills in under 7 days at the current rate), plus memory over 90 % for 10 minutes | none | todo |
| A4 | User groups: groups of users (Network team, Server team, Management) that actions and on-call target; API, audit; shown under Admin > Users and roles | none | todo |

### B. Problems

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| B1 | Problem timeline: a `problem_events` table (opened, value or severity change, notification sent or failed, ack, unack, comment, escalation step, closed); existing problems get an "opened" event; API `GET /problems/{id}/events` | none | todo |
| B2 | Acknowledge and unacknowledge with a comment: sticky (until OK) or until the next state change, optional "stop escalation", who and when; comments on problems, hosts and services | B1 | todo |
| B3 | Manual close (only where the trigger allows it), change severity with a reason, suppress until a time, ticket number with link | B1 | todo |
| B4 | Problems API: list with filters (state, severity, site, folder, tag, host group, acked, in downtime, text) and paging, live updates, bulk acknowledge, comment and close, durations (time to acknowledge and to resolve) | B2, B3 | todo |

### C. Downtime and dependencies

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| C1 | Scheduled downtime on hosts, services, folders, tags or host groups (start, end, reason, author); sets `suppressed` in the state engine; problems opened in downtime are marked and left out of SLA; a problem still open when downtime ends alerts then (#23) | B1 | todo |
| C2 | Recurring downtime: daily, weekly, or monthly by weekday ("2nd Tuesday 22:00 to 02:00") in a chosen time zone, across daylight saving changes (#77) | C1 | todo |
| C3 | Host parents (hand-set, several allowed, no loops): all parents DOWN makes the host UNREACHABLE and quiet; the problem links to the root problem as a symptom | B1 | todo |
| C4 | Service dependencies ("if A is CRITICAL, don't alert for B", #73), and alerts-off hosts (checked, counted for SLA, can be a parent, never notify) | C3 | todo |

### D. Alerting engine

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| D1 | `sentinel-notify` crate and the outbox: `notifications` and `delivery_attempts` tables, a worker with 3 retries and backoff, delivery log API; the Email channel reuses the SMTP settings | B1 | todo |
| D2 | Message templates per channel and event (problem, recovery, update) with macros (`{HOST.NAME}`, `{EVENT.SEVERITY}`, `{ITEM.VALUE}`, `{EVENT.DURATION}`, ack link), live preview, safe escaping per channel (HTML, Markdown, plain) | D1 | todo |
| D3 | User media: each person's media entries (email address, phone, Teams or Webex address, ntfy topic) with a severity filter and active hours (a time period); profile API; the UI says "media", never "medium" | D1, A3 | todo |
| D4 | Actions: conditions (severity, site, folder, host group, tag, host, service, problem name, time period, acked, in downtime) combined with and/or or a formula; the built-in "Tell the team" action | D3, A4, C1 | todo |
| D5 | Operations and escalation steps (from and to step, step length, stop when acknowledged); recovery and update operations; pause during downtime and for symptoms; database-driven escalation that survives restarts | D4, C4 | todo |
| D6 | Batching and storm guard: a digest per channel every N seconds (default 10); over X alerts in Y minutes collapses into one summary | D5 | todo |
| D7 | Test and replay: test a channel; replay an action against a past problem to see who would have been told, and when | D5 | todo |
| D8 | Channels, set 1: Microsoft Teams, Webex messaging, Slack, Discord, ntfy, Pushover, Gotify, generic webhook with a JSON template (see choice 1) | D2 | todo |
| D9 | Channels, set 2: SMS (Twilio and email-to-SMS), Telegram, Matrix, Signal, PagerDuty, Opsgenie (see choice 1) | D8 | todo |
| D10 | Acknowledge from the message: a signed, one-use, expiring ack link in email, Teams and Slack (with MFA if the session is old); Webex "ack" reply | D5, D8 | todo |
| D11 | Webhooks out: problem and change events to any URL, signed with HMAC, with retries and the delivery log | D1 | todo |
| D12 | Self-monitoring alert: Sentinel pings an outside dead-man's switch (a URL you choose, such as healthchecks.io or your own) so someone notices when Sentinel itself goes down | D1 | todo |
| D13 | Ticketing connector layer (vendor-neutral, ticket ids kept per problem), with Zoho Desk as the first connector (Zoho Desk API with OAuth): open one ticket per problem, route it to a department and assignee from host tags, update, close and reopen; assign, comment and close in Zoho Desk come back by webhook. PRISM follows in phase 8 on the same layer (owner, 2026-12-23) | D5 | todo |

### E. Pages

| ID | Task | Design | Needs | Status |
| --- | --- | --- | --- | --- |
| E1 | Problems page: fills the page height; columns include "Started" and "Times fired"; filters, saved views, bulk actions, live | Problems | B4 | todo |
| E2 | Problem detail: one layout with a type-specific chart and evidence, timeline, actions run, suppressed dependents, ack and comments, Quick actions (Check now, Ping, Traceroute), runbook link | Problem detail (switch down, disk full, uplink busy, HA failover) | E1, C3 | todo |
| E3 | Overview, approved version: verdict banner with totals, full-width Active problems (capped, scrolls), Problems in the last 24 h, Noisiest in the last 7 days, Sentinel server health tiles (CPU, memory and disk from A5); Availability by category | Overview (Main) | E1, A5 | todo |
| E4 | Downtimes page: active, scheduled and recurring; calendar of past and upcoming downtime (also covers the "Change and maintenance calendar" Should row) | Downtimes | C2 | todo |
| E5 | Actions page: list, editor with conditions, steps and operations, plain-words summary, test and replay | Actions | D5, D7 | todo |
| E6 | Integrations > Alert channels: "Alerting: how messages reach people", channel setup and message template with live preview, test button | Integrations, Alert channels editor | D2, D8 | todo |
| E7 | Media on the profile page and under Users and media; time periods and user groups editors | Profile, Users and roles | D3, A3, A4 | todo |
| E8 | Delivery log page: every send with action, step, channel, recipient, outcome and error | Delivery log | D1 | todo |
| E9 | Getting started: the "Set up alerts" step, and first-run setup step 4 (alerts) | First-run setup | D4, E6 | todo |
| E10 | Surveillance (TV wall) dashboard, built in: sites or groups by category (Network, Servers, Power, Websites), worst state per cell; TV mode | Dashboards: Surveillance | E3 | todo |
| E11 | Keyboard: `a` acknowledge, `d` downtime, `c` comment, `j`/`k` to move in lists (Should) | none | E2 | todo |

### F. Sign-in, configuration safety, Help

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| F1 | Sign in with Microsoft (Entra ID, OIDC with PKCE, state and nonce): the button shows only when configured; roles from Entra groups; MFA comes from Microsoft; local accounts keep working (see choice 4) | A1 | todo |
| F2 | Config snapshots with rollback: every settings change is saved, and an admin can restore an earlier snapshot (MFA, audit); covers folders, rules, tags, actions and channels | D5 | todo |
| F3 | Pending changes (Should): big edits (bulk, imports, rule changes) are staged, shown as a diff, then activated together; optional "review every change" mode, off by default | F2 | todo |
| F4 | Your own Help articles: admins write Markdown runbooks with images (sanitized), private to the install and included in backups; runbook links from services, rules and profiles to a problem | E2 | todo |

### G. Nagios move

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| G1 | Nagios import: parse a Nagios configuration (hosts, host groups, services, commands, contacts, time periods, dependencies); a review screen shows what mapped cleanly, what needs a decision and what didn't carry over, and nothing is saved until you confirm | C4, D4, A3 | todo |
| G2 | Side-by-side run: for a set period, list every disagreement (Nagios alerted and Sentinel didn't, or the other way round) so Nagios can be retired with confidence (see choice 3) | G1, D5 | todo |

### H. Finish

| ID | Task | Needs | Status |
| --- | --- | --- | --- |
| H1 | Exit test: a synthetic core switch with 40 children; pulling its uplink sends exactly one alert listing the suppressed hosts; an unacknowledged problem escalates at 10 minutes; the alert storm guard holds at 500 problems in one minute | D6, C4 | todo |
| H2 | Phase security review: update the threat model (channels, webhooks, ack links, Entra, Zoho Desk, script operations), `npm audit`, review sealed secrets | all | todo |
| H3 | Owner sign-off: walk through every phase 2 page in the homelab; update the "Phases" line in `v2/CLAUDE.md` | H1, H2 | todo |

## Order and parallel work

Suggested order: A, then B, then C, then D1 to D5, with the pages following
their API (E1 after B4, and so on). Two threads can work at once, as in
phase 1: one builds the backend (A to D, F, G, H) and one builds the pages
(E). The first usable milestone is **B4 + C1 + D5 + E1 + E2**, which gives
problems you can acknowledge, downtime, and email alerts with escalation.
That is enough to start a side-by-side run with Nagios early.

## Page designs for this phase

All on the owner's mockup canvas, locked on 2026-12-09 and 2026-12-10.

| Page | Canvas page | Help article |
| --- | --- | --- |
| Overview | Overview (Main, option D) | overview.md (update) |
| Problems | Problems | problems.md |
| Problem detail | Problem detail (4 examples) | problem-detail.md |
| Downtimes | Downtimes | downtime.md |
| Actions | Actions | actions.md |
| Alert channels | Integrations: Alerting, Alert channels editor | alert-channels.md |
| Media, time periods, user groups | Profile, Users and roles | your-media.md, time-periods.md |
| On-call (if chosen) | On-call | on-call.md |
| Delivery log | Delivery log | delivery-log.md |
| Surveillance dashboard | Dashboards: Surveillance (TV wall) | tv-wall.md |
| Sign in with Microsoft | Authentication, Sign in | sign-in-with-microsoft.md |
| Nagios import | Settings or Integrations (to be drawn, see choice 3) | moving-from-nagios.md |

## Should and Could items (after the Musts, if time allows)

Flexible downtime, change severity, suppress, ticket link, ack from the
message, keyboard shortcuts, pending changes and on-call rotations are
**Should** rows. They are listed in the task table so they are not lost,
but they can slip to phase 3 without blocking the exit test.

## Choices for the owner

1. **Which alert channels ship in phase 2?** The feature list has 18.
   Suggestion: email, Teams, Webex, ntfy, SMS by email gateway and webhook
   first (D8). The rest (D9) come after the exit test, or in phase 3 if
   time runs short.
2. **Phone calls ("press 1 to acknowledge").** These need a paid voice
   provider such as Twilio, with a monthly cost. Build them in phase 2, or
   later? Suggestion: later.
3. **Nagios side by side.** How should Sentinel learn what Nagios alerted?
   Options: read Nagios's `nagios.log` alert lines (simplest, works with
   any Nagios), Livestatus, or a copy of Nagios's emails. Separately,
   imported Nagios plugin checks need the agent (phase 5). Until then they
   would come in as "waiting for the agent", unless plugins may run on the
   Sentinel server itself. Suggestion: read `nagios.log`, and park plugin
   checks until the agent exists.
4. **Sign in with Microsoft: where to test it?** It needs an app
   registration in an Entra tenant. Options: a free Microsoft 365 developer
   tenant for the homelab first, then your work tenant, or the work tenant
   straight away. Suggestion: the developer tenant first.
5. **Zoho Desk.** Answered 2026-12-23: Zoho Desk is the first connector
   (it is the desk in use today); PRISM moves to phase 8. Still open: a
   Zoho Desk test portal or department to point Sentinel at while building,
   and which department and assignee each tag routes to.
6. **"Run a script" operations.** Running a script on the server when a
   problem opens is powerful, and it is risky on a tier-0 system.
   Suggestion: admins only, scripts only from one folder on the server
   (`/etc/sentinel/scripts`), off by default, and every run audited.
7. **Default escalation.** "Tell the team" sends at once. Should it repeat
   every 30 minutes until someone acknowledges? Suggestion: yes, for High
   and Disaster only.

## Notes for later tasks

(One line per task as it merges.)
