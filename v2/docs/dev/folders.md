# Folders, sites and inherited settings (developer notes)

Code: `crates/sentinel-server/src/folders/` (service in `mod.rs`, the
resolver and the list of inherited settings in `resolve.rs`), endpoints in
`src/api/folders.rs`, store in `crates/sentinel-store/src/folders.rs`.
Schema: `migrations/0008_folders.sql`. Tests:
`crates/sentinel-server/tests/folders.rs`. User-facing:
`v2/help/folders-and-sites.md`.

## The tree

- One root, **All hosts**, id 1 (`folders::ROOT`), created by the
  migration. Only it has no parent (`folders_root` CHECK). It cannot be
  moved, deleted or made a site.
- Any depth. Names are 1 to 128 characters without `/`, unique among
  siblings without regard to case (`folders_sibling_name` index).
- **Sites** are folders with `is_site`, plus address, latitude/longitude
  (both or neither), networks (`CIDR[]`, normalized to the network
  address) and notes. Site fields must be empty on plain folders. **No site
  inside a site**: refused on create, on flagging (an ancestor or
  descendant is a site) and on move. Scopes (B6) are usually sites, and
  each folder has at most one site above it (`FolderView.site_id`).
- A folder is deleted together with the folders inside it (`folders/deletion.rs`).
  `GET /folders/{id}/deletion` says what goes along and what is in the way;
  `DELETE /folders/{id}?with=3,4` names every folder inside that was confirmed. One that is
  not named (added meanwhile) refuses it, and without `with` only a folder without folders
  goes. All or nothing, one audit entry per folder, from the bottom up.
- In the way: hosts, scopes (users, groups, open invitations), host groups, rules, alert
  actions, credentials and redundancy groups, in any of the folders. They are never changed
  or deleted for the caller; most are `ON DELETE RESTRICT` as well. A new table that points
  at a folder belongs either there or in `folders::along` (what goes along).
- Every tree change (create, update, move, delete) takes
  `folders::lock_tree` (a transaction advisory lock) first, so two moves at
  once cannot make a cycle. Cycle check: the new parent's chain to the root
  must not contain the folder.
- Every write calls `record_change`: object `folder` (the `FolderView`
  before/after) or `folder_setting` (`"<folder>:<key>"`).

## Inherited settings and the resolver

`resolve::INHERITED` lists the settings folders can set, each with a value
kind and a global default: `check.interval_seconds` (60),
`check.retry_interval_seconds` (60), `check.max_attempts` (3),
`agent.report_interval_seconds` (30), `time_zone` ("UTC", checked against
`pg_timezone_names`; a site's time zone is this setting on the site's
folder). Add new ones there and to the help article.

`resolve::resolve(Layers)` is pure: the first value in **host override >
rule (most specific first) > folder (nearest first) > device profile
default > global default**, with a `Source` saying where it came from
(`{"kind": "folder", "folder_id", "folder_name"}`, `{"kind": "global"}`,
...). `Folders::effective_settings` fills the folder and global layers
from `folders::chain_settings` (one recursive query, nearest first). For
hosts, `rules::Evaluator` fills the host, rule and folder layers (see
`rules.md`); phase 3 adds device profiles. The global default is the registry's default for now;
when a global settings page exists (E-tasks) read it there.

## API

| Endpoint | |
| --- | --- |
| `GET /folders` | every folder with `path`, `site_id` and `hosts` (in it and below it), as `FolderListing` (flat; the UI builds the tree) |
| `POST /folders` | `{parent_id, name, notes, site?}`; `site` present makes a site |
| `GET`, `PUT`, `DELETE /folders/{id}` | `PUT` replaces name, notes and site details |
| `GET /folders/{id}/deletion` | what deleting it takes along, and what is in the way |
| `POST /folders/{id}/move` | `{parent_id}` |
| `GET /folders/{id}/settings` | every inherited setting: value, source, `set_here` |
| `PUT`, `DELETE /folders/{id}/settings/{key}` | `{value}`; delete makes it inherit again |

All take `Caller`; changes need `inventory.edit`. Every `Folders` method
takes the caller's `Scope`: out-of-scope folders are 404, scope roots cannot
be moved or deleted by that user, and folders in anyone's scope cannot be
deleted (409). See `roles.md`.

## Finding an address

`GET /maps/address-search` says who is asked (`maps.search`), `POST` with `{address}` returns at
most 5 places. Code: `maps/search.rs`, `api/address_search.rs`; the field is `folders/AddressField.tsx`.

- **Why OpenStreetMap (Nominatim):** Google's
  [terms](https://developers.google.com/maps/documentation/geocoding/policies) want coordinates deleted
  after 30 days and shown only on a Google map, and it needs a key and a billing account.
- **The rules of the public server**
  ([policy](https://operations.osmfoundation.org/policies/nominatim/)): no search while typing, one request
  per second for the whole application, answers cached, a `User-Agent` of our own, credit shown, and
  users can switch to another server without an update (`maps.search_url`). `search.rs` holds one
  lock during a request and keeps 100 answers for a day. Never call it from a job or in a loop.
- **The server asks**, over `Outbound`, not the browser, so the CSP stays as it is.
- An American address is written as on a letter; elsewhere the place in full is used, as the
  order differs by country. Without a house number in the answer, what was typed stays.
- No test calls the real server.

## The page

`web/src/pages/Folders.tsx` with its parts in `web/src/folders/`:
`tree.ts` (tree, chain, where a folder may move, tags from the chain; unit
tested), `FolderTree`, `FolderCard`, `FolderDialogs`, `DeleteFolderDialog`. The picked folder is
in the address (`?folder=2`). Someone limited to some sites sees those at
the top of the tree. Tags are read per folder of the chain and combined in
the browser. `inventory/SettingDialog` sets one setting on a host or a
folder; `SettingField` in it is the control for one setting's value.
Buttons that change folders, rules or tags show with `canEverywhere`, which
mirrors `require_everywhere` on the server. Browser tests:
`e2e/config.spec.ts`, `e2e/folders.changes.spec.ts`.
