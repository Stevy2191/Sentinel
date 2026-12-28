# Host groups (task C4)

Code:
- `crates/sentinel-server/src/host_groups.rs`: membership and the service.
- `src/api/host_groups.rs`: the endpoints.
- `crates/sentinel-store/src/host_groups.rs`: the queries.
- `migrations/0015_host_groups.sql`.

Tests: `crates/sentinel-server/tests/host_groups.rs`, plus the
`same_thing_is_or_different_things_are_and` unit test. User-facing:
`v2/help/host-groups.md`.

## Model

- `host_groups`: name (unique, any case) and description.
- `host_group_conditions`: one row per condition, kind `folder`
  (`folder_id`, `subfolders`), `tag` (`tag_group_id`, `choice_id`) or
  `label` (`label_key`, optional `label_value`). For the Site tag group
  `choice_id` is the site's folder id, so it has no foreign key.
- `host_group_hosts`: hosts picked by hand. They are deleted with the
  host.

Folders and tag groups use `ON DELETE RESTRICT`, so a group never grows
silently because a condition disappeared. The services check first and
answer 409 with the group's name:
- `FolderError::InHostGroup`, from `host_groups::using_folder` (this also
  covers Site choices);
- `TagError::InHostGroup`, from `using_tag` when a choice is removed or a
  tag group is deleted.

If a site stops being a site, a Site condition on it simply matches
nothing.

## Membership

`host_groups::matches(&HostFacts, &[Condition])` is pure. Conditions are
keyed by "thing": `folder`, `tag:<group>` or `label:<key>`. The conditions
for one thing are ORed, and the things are ANDed. No conditions means no
match.

`World::load` reads folders, hosts, `tags::resolved` and labels once.
`tags::resolved` gives the resolved tag of every host and group, using the
same host → folder → auto → default order as the Tags page. Members are the
matched hosts plus the picked ones.

Nothing is cached, so membership is always current. About 800 hosts is the
target size. If this gets slow, cache `World` per request before anything
else.

Other features (C5 rules, phase 2 downtimes and actions, reports) call
`HostGroups::membership(conn)` to get group id → host ids, which is not
scoped, and filter by scope themselves.

## Access

- **Reading:** anyone signed in. Member counts, `hosts` and `/members`
  only include hosts in the caller's scope. A folder condition outside
  scope shows `folder: null`, and a Site choice outside scope shows
  `choice: null`.
- **Writing:** needs `inventory.edit` everywhere and `Scope::All`. A scoped caller gets
  403, because a group spans sites.
- **Audit:** changes are recorded with `record_change` (object type
  `host_group`), with before and after holding name, description,
  conditions and picked hosts.
- **Rules (C5):** rules match on host groups; a group a rule uses cannot be
  deleted (409). Rules reuse `Catalog` (checking and naming conditions),
  `hit` and `HostGroups::facts`.
- **Roles (B9):** role grants give permissions on host groups (see
  `roles.md`); a group a grant uses cannot be deleted (409). Seeing stays
  folder-scoped (B6): host groups limit changes, never reads.

## Endpoints

| Endpoint | Permission | What |
| --- | --- | --- |
| `GET /host-groups` | signed in | groups with conditions (with names), picked hosts and member count |
| `GET /host-groups/{id}` | signed in | one group |
| `GET /host-groups/{id}/members` | signed in | `[{id, name, matched, picked}]` by name |
| `POST /host-groups`; `PUT`, `DELETE /host-groups/{id}` | `inventory.edit`, all sites | `{name, description, conditions: [{kind, ...}], hosts: [ids]}`; PUT replaces conditions and picked hosts |
| `GET /hosts/{id}/groups` | signed in | `[{id, name}]` |

Limits: 50 conditions and 2,000 picked hosts per group. Duplicate
conditions are dropped. Label keys and values use the label rules
(`labels::check_label`).
