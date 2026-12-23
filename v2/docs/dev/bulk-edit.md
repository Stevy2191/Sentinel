# Bulk edit and Clone host (developer notes)

Code: `crates/sentinel-server/src/bulk.rs` (bulk edit),
`Hosts::clone_host` in `src/hosts.rs`, endpoints in `src/api/hosts.rs`,
`sentinel_store::hosts::copy_config`. Tests:
`crates/sentinel-server/tests/bulk.rs`. User-facing:
`v2/help/bulk-edit-and-clone.md`.

## Bulk edit

| Endpoint | |
| --- | --- |
| `POST /hosts/bulk/preview` | `BulkEdit`: `host_ids` (1 to 1,000), and any of `folder_id`, `tags` (`{group_id, choice_id}`; null clears the host's own tag), `set_labels`, `remove_labels`, `settings` (`{key, value}`; null inherits again) |
| `POST /hosts/bulk/apply` | the same body plus `preview_id` from the preview |

**One code path.** Preview and apply both run `BulkEdits::run`: lock the
folder tree, the tags lock and every host row (`FOR UPDATE`), take a
snapshot of each host, make the changes, run `tags::autofill`, take a
second snapshot, and diff. Preview rolls the transaction back; apply
commits. So the preview is exactly what apply does, inherited values and
auto-filled tags included.

**Snapshots** are what a person sees, by field: `Folder` (path),
`Tag: <group>` (choice and source), `Label: <key>`, `Setting: <key>`
(effective value and source, from `rules::Evaluator`). A field that only
changes source (moved from one folder's value to another's) counts as a
change.

**`preview_id`** is the first 16 bytes of SHA-256 over the checked edit
and the per-host diffs. Apply recomputes it inside its transaction and
refuses with 409 (`BulkError::Stale`) when it differs: someone changed a
host, a folder setting, a rule or a tag since the preview. It is not a
secret or a capability; permissions are checked again on apply.

**Permissions.** Like single-host edits: `require_on_hosts(inventory.edit)`
for every host before the service runs, then (for people whose grant is
limited to host groups) every host must still be in a group they may edit
after the change, or 403 and a rollback. Settings are checked with
`folders::check_setting`; tags with `Tags::checked`; Site cannot be set.

**Audit.** One `config_changes` row per changed host (object type
`host_bulk_edit`, before and after snapshots) and one `hosts.bulk_edit`
audit event with the edit and the preview id.

**Credentials** are part of the feature-list row but do not exist yet:
they arrive with SNMP in phase 3. When they do, if they are inherited
settings they are covered already; if they get their own field, add a
change kind here and a snapshot field.

## Clone host

`POST /hosts/{id}/clone` with `name`, `address`, `dns_name`, `folder_id`
(default: the source's folder). It goes through the same path as create
(`Hosts::create_from`), so the name check, the host-group check and the
`host` create record are the same. Inside that transaction
`hosts::copy_config` copies `host_settings`, manual `host_tags` and manual
`host_labels`; auto-fill then fills automatic tags. A `hosts.clone` audit
event names the source. Extra addresses, automatic tags and labels and the
state are not copied. The source's check target is kept when the clone
has that kind of target, else the usual default applies. A clone of a host
with an address or DNS name must have one too.

**Services and triggers** are copied in the same transaction
(`Services::copy_in`, then `Triggers::copy_in`), each with its own create
record, and the answer lists the services as for `POST /hosts`.

- `crate::repoint::Repoint` swaps the source's addresses, DNS name and name
  for the clone's in settings that hold a host: website `url` and `Host`
  header, `server_name`, DNS `name`, `server` and (for the host's own name)
  `expect`, `domain`; also in the host's links and its `web.link`. Whole
  values only. A new setting that can name the host must be added there.
- Secrets are opened and sealed again for the new service id, but only when
  the caller may edit the source: otherwise a clone with an address of
  their choice would send them the password.
- Push checks get a new token, returned once.
- A service with something missing is copied `paused` with a note.
- Service states are kept; `self` services and the triggers of Sentinel's
  own host are skipped.
- `expr::without_host` turns `/source/metric` into `metric` in triggers.

Phase 3 adds device profiles and credentials, phase 5 the agent: decide
then whether a clone copies them (credentials yes, an agent identity
never).
