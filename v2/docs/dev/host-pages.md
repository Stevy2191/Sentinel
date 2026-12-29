# Host and service pages (developer notes)

Code: `crates/sentinel-server/src/api/{history,tools}.rs`,
`crates/sentinel-store/src/history.rs`, `crates/sentinel-probes/src/trace.rs`,
migration 0026, and `v2/web/src/pages/HostDetail.tsx` with its parts in
`v2/web/src/host/`. User-facing: `v2/help/host-page.md`
and `v2/help/service-page.md`.

## The page

`/hosts/:id?tab=services|history|settings`. The tab is in the address, so it
can be linked to. Its data comes from separate requests, each cached on its
own and loaded again on live changes (`meta: LIVE`):

| What | Request |
| --- | --- |
| The host | `/hosts/{id}` |
| Its state now | `/status/hosts?host_id=` (the row the list shows, so they never disagree) |
| Services | `/status/services?host_id=` |
| Problems, open first | `/hosts/{id}/problems` |
| State changes | `/hosts/{id}/history?service_id=&hard=&limit=&offset=` |
| Who changed what | `/hosts/{id}/changes` (needs `inventory.edit` on the host) |
| Settings and Rule explain | `/hosts/{id}/rules` |

**A server** (a host with an agent) has its own Overview and the tabs Disks,
Network and System services, drawn in `docs/mockups/layouts/`. The rule: the first
page has only what tells whether something is wrong; a new kind of data goes in
the tab it belongs to. Services, the list of checks, comes after History, just before
Settings; other hosts have it second. Its tabs have no All data and Triggers: `?tab=data` and
`?tab=triggers` still work and open under Services, which links to them.
`useTroubles` (`agents/use-troubles.ts`) counts the checks in trouble behind each
tab; what no check watches does not count.

`StatesCard` is the list of containers and of system services: `narrowed` searches and
filters it, and it scrolls in its own box once all are shown. The switches under Monitor
(`agents/monitor.ts`, `MonitorNote.tsx`) ignore an offer; see `docs/dev/agent.md`.

`service_id=0` means the host check itself. A tab of a later phase adds a
key to `TABS` and its component; nothing else changes.

**Overview.** Two columns end at the same height: the cards on the right set it,
and `DayGraphs` takes what the services leave free on the left (`fill` of
`MiniGraph`). Up to 5 services give it two rows. `dayValues` picks up to four
values by the kind of host. The services scroll inside their card.

`HostFields` with `host-draft.ts` is the one form for a host's own fields:
the draft is all text, the server checks it, and its messages show at the
fields.

These three lists grow over time, so they go in `host/PastBox.tsx`: 50 rows a
page (`limit` and `offset`; the answer is `{items, total}`), in a `ScrollBox`
that scrolls inside its card, with a `Pager` below it. A table in a
`ScrollBox` gives its head `STICKY_HEAD`.

## A service's page and form

`/services/:id` (`pages/ServiceDetail.tsx`, parts in `web/src/service/`).

`service/kinds.ts` describes every kind of check: its settings, their
defaults, which ones apply when, which are secrets, and which are limits on
which measurement. The form, the table of thresholds and the dashed lines
on the graphs all come from it, so a new kind or setting is one entry
there. The server stays the judge: its messages come back as
`params.<key>` and `secrets.<key>` and show at the fields. Defaults in
`kinds.ts` are only shown, never sent.

Secrets are never sent to the browser. The form says which are stored
(`secrets_set`); an empty box keeps them.

`status/Graph.tsx` draws one measurement with axes. A limit more than 1.6
times above the highest value is left out, as it would press the line flat.

## Add host

`pages/AddHost.tsx` first asks what to monitor, then shows a form for that
(`?what=<id>`, so Back works). The answers are `WHATS` in `add/whats.ts`:
what to type, the one check it is about (`main`), the setting of that check
that takes what was typed (`into`), and checks that go well with it
(`picks`). A device has no `main`, only the list. Everything else is saved
with host check `none`. A later phase adds an entry there, such as a switch
over SNMP.

It sends the host and its checks in one
`POST /hosts` with `services`. The server adds all or nothing in one
transaction, and reports every mistake at once as `services.<n>.<field>`;
`errorOf` in `add/picks.ts` hands each row its own. Push addresses come
back only in that answer. Tags are set afterwards, one by one: a failure
there is only a message, as the host exists.

The checks on offer for a device are `OFFERED` in `add/picks.ts`. Those marked `named`
need a DNS name and are hidden without one.

## What fits the host

`useHostTools` (`host/host-tools.ts`) runs ping and the like. `HostToolsMenu` shows it
at the top of a host's page, `QuickActions` as buttons on a problem's page and the network map.
`host/host-kinds.ts` maps `host.kind` to what is on offer, hides settings that
only mean something for a device, and gives the address of **Open website**.
The edit form shows address and host check for a device, and keeps them under
Advanced for anything else. A host without a host check has the state of its
services as its badge (`hostLook` in `status/states.ts`); the server still
says `none`, so sorting and filters do not change.

## Triggers

`host/TriggersTab.tsx` lists a host's triggers and `TriggerDialog.tsx` adds
and changes one. While typing, each expression goes to
`POST /hosts/{id}/triggers/check` after 400 ms; an answer is shown only
while the text is still the one it was asked about. The same goes for a
test. `GET /hosts/{id}/metrics` (at most 500) offers the names. Positions
of mistakes count characters, not UTF-16 units: use `splitAt`.

## State history

`log_state_change()` runs on `check_status` and adds a row to
`state_changes` when the state or soft/hard changes, so no writer can
forget it. The first result has no `old_state`. Rows go by service name,
like problems and series: renaming a service renames them
(`services::rename_history`), deleting it removes them
(`services::forget_series`). `retention::apply` removes rows older than
`retention.state_history_days` every hour.

## Ping and traceroute

`POST /hosts/{id}/tools/{ping,traceroute}`:

- need `tools.use` on the host, and write `tools.ping` or
  `tools.traceroute` to the audit log before anything is sent;
- go only to the address or DNS name stored on the host. The request
  carries no target, so the tools cannot be used to scan;
- are runs of the [network tools](network-tools.md): the same limits (503
  beyond them) and the same history.

`trace()` sends pings, or UDP where they are not allowed, with a growing hop
limit and reads the ICMP answers from each socket's error queue (`IP_RECVERR`), through `nix`. That
needs no privileges, unlike raw ICMP. Six hops are asked at once; it stops
at the host, at 30 hops, or when 12 hops in a row say nothing.

## Browser tests that change the inventory

Tests that add or remove hosts or services go in `e2e/*.changes.spec.ts`.
They run after all others, which count hosts.
