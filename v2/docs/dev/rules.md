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
- `Evaluator::load(conn)` reads rules, every host's facts
  (`HostGroups::facts`: folder chain, resolved tags, labels, groups,
  name) and all folder and host settings once; `settings(host)`,
  `value(host, key)` and `explain(host)` are then pure. Use one per
  request; D4's scheduler should build one per reload and must reload on
  rule, folder, tag, label, host group and host changes.
- The resolver's rule layer (`Layers::rules`) holds the winning rule per
  key; `Source::Rule { rule_id }` names it.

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
| `GET /hosts/{id}/rules` | Rule explain |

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

- Service name patterns arrive with services (D tasks): add a
  `service_name` column and a service subject to `miss`.
- Folder views do not show rule values (rules match hosts, not folders).
