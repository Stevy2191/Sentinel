# Rules, "Thresholds and settings" (task C5)

Settings for many hosts at once. Code: `crates/sentinel-server/src/rules.rs`
(rule sets, checks, matching, `Evaluator`, Rule explain),
`src/api/rules.rs` (endpoints), `crates/sentinel-store/src/rules.rs`,
`migrations/0017_rules.sql`. Tests: unit tests in `rules.rs`,
`crates/sentinel-server/tests/rules.rs`. User-facing:
`v2/help/thresholds-and-settings.md`.

## Model

- **Rule sets are code**, not rows: `rules::RULE_SETS` (key, title, topic,
  `Mode`, setting keys). Every key in `folders::resolve::INHERITED` is in
  exactly one set (unit test). A new inherited setting needs a set; a new
  threshold topic adds a set with its keys.
- `rules(rule_set, position, host_name, settings JSONB, enabled,
  expires_at, note)`: `settings` is an object of keys from the set, each
  value checked by `folders::check_setting`. Positions are 0..n per set;
  create appends, delete renumbers, `PUT /rule-sets/{set}/order` reorders.
- `rule_conditions`: folder, tag, label (as host groups) and `host_group`,
  all `RESTRICT`. Folder, tag (group or choice) and host group deletes
  refuse with `InRule("rule 2 in Intervals and attempts")` (409) via
  `rules::describe` and the store's `using_*`.
- Changes take advisory lock 7315 and are audited (`rule`, and `rule_set`
  for a new order).

## Matching and evaluation

- Conditions: same thing ORed, different things ANDed, reusing
  `host_groups::hit`; host group conditions are one "thing". No conditions
  = every host. `host_name` is a case-insensitive regex (regex crate:
  linear time; size limits 1 MiB; at most 200 characters), matched
  unanchored, so use `^`/`$`.
- Disabled rules and rules past `expires_at` (computed in SQL as
  `expired`) never match.
- `Mode::Merge`: for each setting, the first matching rule that sets it.
  `Mode::FirstMatch`: only the first matching rule counts (for sets where
  settings belong together, such as credentials later).
- **Rules for some checks** (migration 0071): in a set with `checks: true` a rule
  can have `check_name` (a pattern, as `host_name`) and `check_types` (kinds of
  services; empty = all), and `port_roles` (migration 0073; only checks of ports that
  are for one of these). Such a rule gives the host itself nothing: `miss_check`
  without a check says "Only for some checks". Ask with
  `value_of(host, Some(Check { name, kind, port_role }), key)`; the scheduler and the judge
  do. Checks read over SNMP are asked together, so their timing is that of
  "SNMP answers" (`devices::ASKED`).
- `Evaluator::load(conn)` reads rules, every host's facts
  (`HostGroups::facts`: folder chain, resolved tags, labels, groups,
  name) and all folder and host settings once; `settings(host)`,
  `value(host, key)` and `explain(host)` are then pure. Use one per
  request; D4's scheduler should build one per reload and must reload on
  rule, folder, tag, label, host group and host changes.
- The resolver's rule layer (`Layers::rules`) holds the winning rule per
  key; `Source::Rule { rule_id }` names it.

## Levels (`levels.*`)

From when on a value is WARNING or CRITICAL (phase 3, B5). One setting per
metric, `levels.` and the metric's name, of the kind `ValueKind::Levels` with
the numbers that are possible. The value is `Limits` of `sentinel-profiles`:

`{"high": {"warning": 80, "critical": 95}, "low": {...}, "for_minutes": 5}`

Each side can have `ok`: once it is a problem, it is one until the value is back at
that. Two more parts look at what was before (`devices/trend.rs`):

- `"full_in_days": {"warning": 7, "critical": 2}`, for storage: the days until 100 % at
  the pace of the last week. The pace is a line through the hourly averages, and
  through those of the last day; the slower one counts, so one large copy is no
  alarm. It needs two days of history, and ends when there is half as much time
  again. Left out, it is that of the profile, also when other levels are set; `{}` is
  never. The generic profile has it, so it is on for every disk that is watched.
- `"change": {"drop_percent": 50, "rise_percent": 100, "since": "usual"}`: far from the
  median of this hour of the week in the last four weeks (at least two of them), or
  from the hour before (`"before"`). WARNING after `for_minutes`. What it is compared
  with stays the same until the value is halfway back, or for a day: then it is
  normal. `CHANGES` in `folders/resolve.rs` says which metrics can have it.

History is read from the graphs once an hour, only for checks that need it, and kept
in memory.

`{}` means never a problem. `null`, the global default, means that nobody set
any, and the device's profile decides. The order for one check is:

**the check's own `params.levels` > host > rule > folder > profile**

`devices::levels` finds the first four, and the scheduler puts the result in
`DeviceCheck::levels`; `Sample::judge` falls back to the profile's. A metric
without a setting can still have levels on its check.

A new metric that people set levels for: a line in `INHERITED`, its key in a
rule set, its name in `web/src/inventory/settings.ts`.

What the levels remember ("for 5 of 10 min") is in memory. After a start,
`Shared::recall` makes a check that was WARNING or CRITICAL so again at once
instead of waiting out its minutes.

## Device web page (`web.link`)

An inherited setting (`ValueKind::WebLink`, default `https://{address}`):
empty or `http(s)://` with only the placeholders `{address}` and
`{dns_name}`, at most 200 characters, no spaces, quotes or angle
brackets. `resolve::web_link` fills it (IPv6 in brackets, `{dns_name}`
falls back to the address) and keeps it only if `url` parses it as
`http`/`https` with a host. `HostView.web_link` carries the result on
host reads and lists; the UI opens it with `target="_blank"
rel="noopener noreferrer"`. Sentinel never proxies it (the owner's
choice: less attack surface); the phase 8 in-browser tunnel is a
separate feature.

## Access

Reads: anyone signed in (`matches` counts hosts in the caller's scope;
folder and Site names outside scope are `null`). Writes:
`require_everywhere(inventory.edit)` and `Scope::All` (`RuleError::Scoped`,
403), as for host groups, since a rule can reach any host.

## Endpoints

| Endpoint | What |
| --- | --- |
| `GET /rule-sets` | sets with their settings, defaults and rule counts |
| `GET`, `POST /rule-sets/{set}/rules` | a set's rules in order; add one at the end |
| `PUT /rule-sets/{set}/order` | `{ids}`: every rule of the set once |
| `GET`, `PUT`, `DELETE /rules/{id}` | one rule (`PUT` keeps set and position) |
| `GET /hosts/{id}/rules` | Rule explain; with `?service_id=` for one check: only sets with `checks`, and of the levels only those it is judged by |

## The page

`web/src/pages/Rules.tsx` with `web/src/rules/`: `rules.ts` (types, what a
rule says in words, the form's draft, order, search; unit tested),
`RuleDialog`, `ConditionRow`. The picked set is in the address
(`?set=checking.agent`). It loads every set's rules at once so the search
covers them all. Settings show with the names in `inventory/settings.ts`;
one that is missing there is kept when a rule is saved. The expiry is
typed in the time zone the pages show (`time/zoned.ts`). Browser tests:
`e2e/config.spec.ts`, `e2e/rules.changes.spec.ts`.

## Not yet

- Rules by the role of a port come with the roles (phase 3, D4).
- Folder views do not show rule values (rules match hosts, not folders).
