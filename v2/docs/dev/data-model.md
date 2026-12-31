# Data model (developer notes)

Every table in the database as of migration 0033, and how they relate.
Rules for writing SQL and migrations are in [database.md](database.md); each
subject's own notes explain its behavior. The plan's "Data model" section
lists the tables of later phases.

The migrations are the truth. To look at a real database:
`psql "$SENTINEL_DATABASE_URL" -c '\d+ services'`.

## The core idea

Everything watched is a **host**. A host has **services**, one per check. A
check has a **state** and may measure values, each stored as a **series**.
A state that stays bad opens a **problem**. Switches, servers and websites
all use the same tables.

```mermaid
erDiagram
    folders ||--o{ folders : "parent of"
    folders ||--o{ hosts : holds
    hosts ||--o{ services : has
    hosts ||--o{ check_status : "state of each check"
    hosts ||--o{ problems : has
    hosts ||--o{ series : "measured on"
    hosts ||--o{ host_pauses : "was paused"
    series ||--o{ metrics : "points (no foreign key)"
```

## Checks are keyed by name

`check_status`, `problems` and `series` do not point at `services.id`. They
use `(host_id, service)`, where `service` is the service's **name**, and
**`''` is the host's own up/down check**, which has no row in `services`
(it comes from `hosts.check_mode`).

So a host check and a service check go through the same code and tables. The
price: a rename must move the rows in all three tables, and a delete must
clean them up. `crate::services` does both in one transaction. Never write
`services.name` anywhere else.

## Tables

### Inventory

| Table | Holds | Worth knowing |
| --- | --- | --- |
| `folders` | The folder tree. A site is a folder with `is_site` | Root is id 1, "All hosts", the only one with no parent. Names are unique among siblings |
| `folder_settings` | Inherited settings set on a folder: key and JSON value | One row per folder and key |
| `hosts` | One row per monitored thing: name, addresses, `check_mode`, notes, `state` (`enabled`, `disabled`, `paused`) | `state` is what people chose, not UP or DOWN. Names are unique in any case |
| `assistants` | AI assistants, their hashed keys and what each may do | [ai-assistants.md](ai-assistants.md) |
| `assistant_codes`, `assistant_tokens` | What AI apps that sign in have instead of a key, hashed | [ai-assistants.md](ai-assistants.md) |
| `assistant_proposals` | Changes that AI assistants propose, the steps sealed | [ai-assistants.md](ai-assistants.md) |
| `pending_changes` | Changes that wait to be activated, sealed; forgotten once decided | [pending-changes.md](pending-changes.md) |
| `config_versions` | Earlier versions of the configuration, one document each | [config-versions.md](config-versions.md) |
| `help_articles`, `help_images` | Your own Help articles and their pictures | `services.runbook` and the setting `help.runbook` hold a slug ([help.md](help.md)) |
| `host_settings` | Inherited settings overridden on a host | |
| `host_pauses` | Every paused period, for availability (#30) | At most one open period per host |
| `services` | One row per check: `kind`, `params`, sealed `secrets`, `state`; push checks also `push_token_hash` (SHA-256 of the URL token) and `push_last_at` ([push.md](push.md)) | Names are unique per host in any case. Same meaning of `state` as on hosts |
| `triggers` | A trigger expression on a host: `service` it is shown under (`''` = the host), `name`, `expression`, optional `recovery`, `severity`, `enabled` ([triggers.md](triggers.md)) | Names unique per host in any case; removed with the host or the service it is shown under |
| `trigger_state` | The last evaluation of each trigger: `firing`, `unknown`, `since`, `last_eval`, `output`, per-call `calls` (JSON) | Not configuration: cleared when the trigger changes |

### Tags, groups and rules

| Table | Holds | Worth knowing |
| --- | --- | --- |
| `tag_groups`, `tag_choices` | Fixed lists such as Role and Criticality | Match by `built_in` key, never by name: people rename them |
| `folder_tags`, `host_tags` | The choice per group on a folder or host | `host_tags.source` is `manual` or `auto`. The Site tag is not stored: it is the host's site folder |
| `tag_suggestions` | Guesses waiting in "Needs a look" | Dismissed guesses stay, so they are not made again |
| `host_labels` | Free `key:value` pairs | One value per key |
| `host_groups`, `host_group_conditions`, `host_group_hosts` | Named sets of hosts, by condition or picked by hand | Membership is computed when asked, never stored |
| `time_periods` | Named hours, such as business hours ([time-periods-and-groups.md](time-periods-and-groups.md)) | Ask through `in_time_period(id, time)` |
| `rules`, `rule_conditions` | "Thresholds and settings" | Rule sets are code (`rules::RULE_SETS`), not rows. `check_name`, `check_types` and `port_roles`: only for those checks of a host |

A folder, tag group or host group that a rule, group, role grant or
someone's scope uses cannot be deleted (`ON DELETE RESTRICT`, or a check in
the service). Otherwise deleting a folder could quietly make a rule match
every host.

### State and problems

| Table | Holds | Worth knowing |
| --- | --- | --- |
| `check_status` | What the state engine knows about each check. Key `(host_id, service)` | `status` is the engine's whole memory as JSON; `state`, `state_type`, `output` and `last_check` are copies to query. No row means PENDING. Only the ingest pipeline writes results here; pausing, disabling, renaming and deleting move or clear rows |
| `problems` | One row per problem, open or closed | Open means `closed_at IS NULL`. A partial unique index allows one open problem per `(host_id, service, trigger)` (#24). `trigger` is `''` for the check's own state |
| `problem_events` | A problem's timeline ([problems.md](problems.md)) | The database itself writes `opened`, `severity` and `closed` |
| `comments` | Notes on a host (`service_id` NULL) or a service | |
| `service_dependencies` | The services a service depends on, on any host | As `host_parents` |
| `service_links` (view) | Those, and the ones that go without saying: checks read over SNMP depend on "SNMP answers", those of an agent on "Agent reports", tunnels on their line | Read this one for causes |
| `line_links` | Which internet line a VPN tunnel runs over, and the check of that line ([vpn-tunnels.md](vpn-tunnels.md#the-line-below)) | Sentinel fills it in. Rows with `line_id` in `service_links` only count while `line_is_down` |
| `host_parents` | The hosts a host is reached through ([one-outage-one-alert.md](one-outage-one-alert.md)) | No loops: refused under an advisory lock |
| `first_at_site` | The first device at a site, where finding parents begins ([connections.md](connections.md#parents-from-links-b5)) | Goes with its host |
| `downtimes`, `downtime_targets` | Planned downtime and what people picked for it ([downtime.md](downtime.md)) | Targets have no foreign key: history survives a deletion |
| `downtime_hosts` | What that comes down to, per host or service, with the times it held | Ask through `downtime_at(host, service, time)` |
| `downtime_series`, `downtime_series_targets` | Downtime that comes back: the pattern and what it is for | Makes `downtimes` rows a week ahead |
| `nagios_links` | Which host or service each name in Nagios became | Filled by the import; goes with its host or service |
| `alert_actions` | Which problems people hear of, in which steps ([alerts.md](alerts.md)) | Conditions and steps are JSON with a `kind` |
| `alert_escalations`, `alert_steps` | How far each action got with a problem | Due steps wait while `alert_pause(problem, time)` gives a reason |
| `alert_templates` | Texts administrators changed ([alerts.md](alerts.md#what-a-message-says)) | Standard texts are in the code |
| `alert_updates` | Events people may still have to hear of | A queue, emptied every few seconds |
| `notifications`, `delivery_attempts` | The outbox and the delivery log | Names are copies; no foreign keys, so it outlives hosts and people |
| `ticket_desks` | The service desk: its sign-in (sealed), rules and last error ([ticketing.md](ticketing.md)) | At most one per kind |
| `tickets`, `ticket_problems` | Tickets that Sentinel opened, and the problems each is about | `problems.ticket` is what people see, also when they entered it |
| `ticket_jobs`, `ticket_comments` | What the desk still has to hear; which of its comments were read | The database itself queues events, except those from the desk |
| `credentials`, `credential_places` | Sign-ins for devices, and the folders and host groups each may be used in ([credentials.md](credentials.md)) | Secrets are sealed. Which ones a host tries are the settings `snmp.credentials` and `ssh.credentials` (ids) |
| `user_credentials` | SSH sign-ins that belong to one person ([credentials.md](credentials.md#a-persons-own)) | Sealed. Read them only for their owner; never join them into lists for others. Go with the user, and when their password is reset |
| `user_devices` | The devices, by SSH key, that a person said may get their password | One key per person and host |
| `ssh_keys` | Who answers when Sentinel signs in to a host's device over SSH ([config-backup.md](config-backup.md)) | The first one stays until a person accepts another |
| `config_copies` | How the nightly copy of a device is doing ([config-backup.md](config-backup.md#copies-g2-g3)) | One row per host; goes with it |
| `device_configs` | Each configuration a device had, one row per change | Sealed. The numbers and names of sections beside it are plain |
| `config_rules`, `config_rule_groups` | What configurations must have, and for whom ([config-backup.md](config-backup.md#rules-g4)) | A host group that a rule names cannot be deleted |
| `config_results` | Whether a device meets a rule, for its newest version | Worked out again when either changes |
| `snmp_devices` | The credential a device accepted last, its profile, description and start ([devices.md](devices.md)) | One row per host; goes with it |
| `interfaces`, `interface_numbers` | Ports of devices, and which number each had when ([devices.md](devices.md#what-is-kept)) | Ids never change; a port that is gone stays. Its state, speed and VLANs are as of the last poll. `role` is what it is for, `bundle_id` the bundle it is in, `watch` whether a person wants a check of it, `usual_speed_bps` its speed when nothing is wrong |
| `neighbors` | What devices hear on their ports over LLDP and CDP, and which host that is ([devices.md](devices.md#neighbors)) | Deleted 90 days after it was last heard. The map draws from it (phase 4) |
| `circuits` | Internet lines and other links of a site, with the port each is on and the site it leads to ([redundancy.md](redundancy.md)) | How one is comes from the port, nothing is stored. The port may be on a device of another site |
| `redundancy_groups`, `redundancy_members` | What backs each other up on a site, how it is, and the site that is cut off when all are down ([redundancy.md](redundancy.md#redundancy-groups)) | The problem is that of its service (kind `group`), which only the group changes |
| `device_profiles` | People's own device profiles, as the files they are ([device-profiles.md](device-profiles.md#peoples-own)) | Those that ship are in the program. `hidden`: no device gets it by itself |
| `mib_files` | MIB files that people added, as they are ([mibs.md](mibs.md)) | Those that ship are in the program. Deleting one takes away names, not checks |
| `device_offers` | What a device offers to be watched ([devices.md](devices.md#offered-and-watched)) | Same metric and instance as the settings of a check. `is_new`: nobody has decided about it. Gone ones go after 30 days, but not ignored ones |
| `device_values` | Every value read from a device, as it is now | Unlogged: empty after a crash until the next polls |
| `host_inventory`, `host_inventory_changes` | Hardware, serials and versions, and each change with its date | Changes are kept for as long as the host |
| `webhooks`, `webhook_deliveries` | Other systems that get events, and their outbox and log in one ([webhooks.md](webhooks.md)) | The database itself queues events, in the transaction that makes them |

### Metrics

| Table | Holds | Worth knowing |
| --- | --- | --- |
| `series` | What is measured: `(host_id, service, metric, instance)`, with its kind and unit | The service `@device` is the device itself, whatever checks it has |
| `metrics` | The points, a number or a text each. Hypertable, one chunk per day | No foreign key to `series`: points of a deleted series age out |
| `metrics_5m`, `metrics_1h`, `metrics_1d` | Averages, minimums and maximums. Continuous aggregates, not tables | Read through `metrics::read`, which picks the right one with `Resolution::for_span` |

### Accounts and access

| Table | Holds | Worth knowing |
| --- | --- | --- |
| `saved_views` | A person's saved list filters | `query` is the page's query string; at most 50 per page |
| `alert_channels`, `user_media` | How each person is reached, for what and when ([alerts.md](alerts.md)) | Everyone starts with email to their account's address (a database trigger). A channel's secrets are sealed ([alert-channels.md](alert-channels.md)) |
| `deleted_hosts`, view `problem_hosts` | Name and folder of deleted hosts that had problems ([problems.md](problems.md#deleted-hosts)) | Kept as long as the problems |
| `user_groups`, `user_group_members` | People that alerts go to together ([time-periods-and-groups.md](time-periods-and-groups.md)) | They give no access |
| `custom_fields`, `host_custom_fields` | What people write down about hosts ([custom-fields.md](custom-fields.md)) | Values are text; a date with a reminder also has a service of kind `date` |
| `on_call_rotations`, `on_call_covers` | Who of a user group is on duty ([on-call.md](on-call.md)) | Ask through `on_call_turns(rotation, from, to)` |
| `users` | Accounts | Raising `token_version` ends all of a user's sessions. There is no `is_admin`: an administrator has role 1. `preferences` is JSON checked by `accounts/preferences.rs`; only the web UI reads it |
| `overview_pages` | [Overview pages people put together](overview-pages.md) | `boxes` is JSON: what each box shows and where, never numbers. The name is unique per person. Goes with the account |
| `microsoft_groups`, `microsoft_group_roles`, `microsoft_group_folders`, `microsoft_group_members` | What each Entra group gives, and who was in it at their last sign-in | See [microsoft-sign-in.md](microsoft-sign-in.md) |
| `directory_groups`, `directory_group_roles`, `directory_group_folders`, `directory_group_members`, `directory_sync` | What each group of Active Directory gives, who is in it, and how the last sync went | See [active-directory.md](active-directory.md) |
| `password_history` | Last five password hashes | |
| `breached_passwords` | Optional offline list | Loaded by an admin |
| `sessions` | Signed-in browsers | Only the token's SHA-256 is stored |
| `mfa_totp`, `mfa_recovery_codes` | Second steps | The authenticator secret is sealed, and so is one waiting to replace it; recovery codes are hashed |
| `passkeys`, `passkey_ceremonies` | Passkeys, and challenges in progress | |
| `invitations`, `password_resets` | One-time email links | Hashed like sessions |
| `api_tokens` | Tokens for scripts | Hashed; never more access than the owner has |
| `roles`, `role_grants`, `role_grant_groups` | What a role may do, everywhere or on host groups | Roles 1 to 3 are built in |
| `user_roles`, `user_scopes` | Who has which roles, and which folders they are limited to | No scope rows means everywhere |

### Platform

| Table | Holds | Worth knowing |
| --- | --- | --- |
| `settings` | Server settings, key and JSON value | Read through `Settings`, never directly: secret values are sealed |
| `first_run` | One row: how far first-run setup got | |
| `config_changes` | Before and after of every configuration change | Written by `record_change` |
| `audit_log` | Who did what, as a hash chain | The database refuses UPDATE, DELETE and TRUNCATE |

sqlx also keeps `_sqlx_migrations`: which migrations were applied.

## What goes when a host is deleted

| Goes with the host (`CASCADE`) | Stays |
| --- | --- |
| Services, settings, tags, labels, suggestions, hand-picked group places, pauses, `check_status`, **`problems`**, `series` | `metrics` points until retention drops them; `config_changes` and `audit_log` forever |

A host's problem history goes with it. To stop checking a host but keep its
history, disable it.

## Conventions

- **Keys:** `BIGINT GENERATED ALWAYS AS IDENTITY`, or the natural key where
  there is one (`(host_id, key)`).
- **Times** are `TIMESTAMPTZ`; a test refuses anything else. Rust code
  passes seconds since the epoch.
- **Words, not numbers,** for states and kinds (`'paused'`, `'http'`), each
  with a CHECK. A new word needs a migration.
- **The database repeats the rules that matter** (CHECKs, unique indexes,
  foreign keys), so a bug in the server cannot store nonsense. The server
  checks first, to give a readable message.
- **JSON** holds what the database never needs to look inside: `params`,
  `settings.value`, `check_status.status`. What is filtered or joined on
  gets a column.
- **Secrets** are sealed (when they must be read back) or hashed (when they
  only need comparing), never plain.
- **People in history are snapshots** (`actor_kind`, `actor_id`,
  `actor_name`), so history outlives the account.

## Growth and retention

A table either stays small or has something that empties it (#26). The test
`every_growing_table_has_retention` fails for a new table until it has a
retention policy, or a line with a reason in `NO_RETENTION`
(`crates/sentinel-store/tests/metrics.rs`).

| Data | Kept (default) | Removed by |
| --- | --- | --- |
| `metrics` | 30 days; compressed after 2 | TimescaleDB, `retention.metrics_raw_days` |
| `metrics_5m` | 1 year | TimescaleDB, `retention.metrics_5m_days` |
| `metrics_1h` | 5 years | TimescaleDB, `retention.metrics_1h_days` |
| `metrics_1d` | Forever | |
| Ended sessions and passkey challenges | Up to an hour after they end | `Store::purge_sessions`, hourly |
| Password reset links; invitations nobody accepted | 1 day; 30 days after they expire | The same |
| `notifications`, `delivery_attempts` | 90 days | `retention::apply`, hourly, `retention.delivery_log_days` |
| `state_changes` | 1 year | `retention::apply`, hourly, `retention.state_history_days` |
| `device_configs` | 2 years, and always the newest of each host | `retention::apply`, hourly, `retention.device_configs_days` |
| `outside_routes` | 30 days | `retention::apply`, hourly |
| `tool_runs` | 90 days | `retention::apply`, hourly |
| `assistant_proposals` | 1 year after they are decided or dropped | `retention::apply`, hourly |
| `pending_changes` | 1 year after they are decided | `retention::apply`, hourly |
| `config_versions` | 1 year, and always the newest 50 | `retention::apply`, hourly |
| `help_images` no article uses | 1 day | `sweep_images`, when an article is saved or deleted |
| Problems, pauses, change history, audit log | Forever, by decision (plan, "Retention") | |

## Changing it

1. Write the next migration; never edit one that is on `main`
   ([database.md](database.md)).
2. Give a new table retention or a reason (above).
3. If a query changed, run `./scripts/test-db.sh --prepare` and commit
   `.sqlx/`.
4. Update this page and the subject's own notes in the same PR.
