# Tags and labels (task C3)

Code: `crates/sentinel-server/src/tags.rs` (resolution, auto-fill,
group editing), `src/labels.rs`, `src/api/tags.rs` (endpoints for both),
`crates/sentinel-store/src/tags.rs` and `labels.rs`,
`migrations/0013_tags.sql` and `0014_host_labels.sql`. Tests: `crates/sentinel-server/tests/tags.rs`.
User-facing: `v2/help/tags-and-labels.md`.

## Model

- `tag_groups`: built-ins 1 to 7 (`built_in` key: `role`, `criticality`,
  `environment`, `site`, `category`, `owner_team`, `patch_group`), own
  groups from 100. Built-ins can be renamed and hidden, not deleted.
- `tag_choices`: `built_in` key on shipped choices (auto-fill matches by
  key, so renames keep working); one `is_default` per group (Criticality
  normal, Environment production). Built-in choices cannot be removed;
  choices in use cannot be removed (409).
- `folder_tags` and `host_tags` (`source` `manual` or `auto`): one choice
  per group. `tag_suggestions`: "Needs a look", kept with `dismissed` so a
  dismissed guess is not made again (a different guess replaces it).
- **Site is never stored**: its value is the host's site folder
  (`TagSource::Site`; choice ids are folder ids). It takes no choices.

The shipped groups live only in migration 0013. `shipped_name`,
`shipped_description` (groups) and `shipped_name`, `shipped_position`
(choices) keep the shipped values for "Reset built-ins to defaults";
`filled_by` is the "Filled in by" text. Built-in groups were seeded with
`position = id`, which reset uses.

## Editing groups

`Tags::create_group`, `update_group`, `delete_group`, `reset_built_ins`, all
under `tags::lock` and audited. `update_group` takes the whole choice list:
listed ids are kept and renamed, entries without an id are added, and
choices left out are deleted (409 for a built-in or in-use choice). Kept
choices are first renamed to `~<id>` so swaps cannot hit the unique name
index, which is why names may not start with `~`. Reset is SQL in
`sentinel_store::tags::reset_built_ins`: built-in groups and choices park
their names the same way, then take their `shipped_*` values. Added
choices move after the built-ins (`position + 1000`). If an own group or
added choice has taken a shipped name, the unique violation becomes a 409
asking for a rename. The Site group takes no choices.

## Resolution (`Snapshot::resolve`)

Host (manual) → nearest folder (walking `parent_id` up) → host (auto) →
group default. Resolution runs in Rust over one snapshot (groups, choices,
folders, folder tags, host tags); about 800 hosts is the target, so the
group counts walk every visible host.

`GET /status/hosts` (and its CSV) carries `tags`: all but Site (which has a
column) and hidden groups (`tags::listed`), those set on the host first and
defaults last. The Hosts list shows two and has the others behind "+2".

## Auto-fill (`tags::autofill`)

Runs in the same transaction after a host is created, updated or moved,
after a host or folder tag changes (every host below the folder), and after
a guess is accepted. It takes `tags::lock` (an advisory lock) first.

- Role: when nothing sets it, a guess from the name (`role_from_name`) goes
  to Needs a look, never straight to the tag.
- Environment: a name word (`test`, `lab`, `dr`) that differs from the
  resolved value becomes a guess, unless a person set the host's own tag.
- From the resolved Role: Category (`hypervisors` for hypervisors since
  migration 0160, which also added it wherever people had chosen `servers`),
  Criticality (`high` for core, firewall,
  hypervisor) and Patch group (`group_a` for servers and hypervisors) as
  `auto` host tags. `auto` never replaces `manual` (SQL guard in
  `set_host_tag`), and a folder tag beats `auto`.

Phase 3 and 5 detection (sysObjectID, agent OS) should set Role as `auto`
when sure and call `tags::suggest` when not.

## Endpoints

| Endpoint | Permission | What |
| --- | --- | --- |
| `GET /tags/groups` | signed in | groups, choices, `hosts`/`unset`/`to_check` counts within the caller's scope |
| `GET /tags/needs-a-look` | signed in | guesses for hosts in scope |
| `POST /tags/needs-a-look/accept` | `inventory.edit` | `{items: [{host_id, group_id}]}` |
| `DELETE /tags/needs-a-look/{host_id}/{group_id}` | `inventory.edit` | dismiss |
| `GET /hosts/{id}/tags`; `PUT`, `DELETE /hosts/{id}/tags/{group_id}` | read; `inventory.edit` | value and `source` per group |
| `GET /folders/{id}/tags`; `PUT`, `DELETE /folders/{id}/tags/{group_id}` | read; `inventory.edit` | a folder's own tags |
| `POST /tags/groups`; `PUT`, `DELETE /tags/groups/{id}` | `settings.manage` | `{name, description, hidden, choices: [{id?, name}]}`; the list replaces the choices |
| `POST /tags/reset` | `settings.manage` | reset built-ins |
| `GET /labels` | signed in | label keys on hosts in scope with values (at most 100) and host counts, plus the known automatic keys |
| `GET /hosts/{id}/labels`; `PUT /hosts/{id}/labels` | read; `inventory.edit` | `{labels: [{key, value}]}` replaces the host's own labels |

Out-of-scope hosts and folders are 404. Audit actions: `tags.group.create`,
`tags.group.update`, `tags.group.delete`, `tags.reset`, `tags.host.set`,
`tags.host.dismiss`, `tags.folder.set`, `labels.host.set`.

## Labels

`host_labels`: one value per `(host_id, key)`, `source` `manual` or `auto`.
Keys are lowercased `[a-z0-9][a-z0-9_.-]{0,63}`; values are 1 to 128
characters, trimmed, with no control characters. These checks are in
`labels::check_label` and in the table's CHECKs. A person may set up to 50
labels per host, and a key Sentinel sets on that host is refused (422).
Detection (phases 3 and 5) calls `sentinel_store::labels::set_auto`, which
replaces a manual label with the same key. `labels::AUTOMATIC` lists the
known automatic keys and the "Set when" text. Labels are on hosts only;
host groups (C4) and rules (C5) match on them.

## The page

`web/src/pages/Tags.tsx` with `web/src/tags/`: `choices.ts` (the choice
list being edited; unit tested), `GroupDialogs`, `NeedsALook`,
`LabelsCard`. `useEveryTagGroup` (all groups) and `useTagGroups` (what
pickers offer) share one query. Browser tests: `e2e/config.spec.ts`,
`e2e/tags.changes.spec.ts`.
