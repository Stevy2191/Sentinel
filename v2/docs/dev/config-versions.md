# Earlier versions of the configuration

Code: `crate::versions` (`doc.rs` the document and comparing two,
`names.rs` names for ids and back, `restore.rs` going back, `share.rs`
files),
`sentinel_store::config_versions`, migration 0061, API
`/api/v2/config-versions`, page `web/src/pages/EarlierVersions.tsx`. Tests:
`crates/sentinel-server/tests/versions.rs`. Help: `earlier-versions.md`.

## Saving

`versions::spawn` looks every 20 seconds whether the audit log has a newer
entry about configuration (`ABOUT` in the store), and every 10 minutes in
any case. If the document differs from the newest version, it is saved with
who made the changes and the difference, which the list shows. A renamed
host changes the document but is not a difference, so it makes no version.

`retention::apply` removes versions older than a year, but never the newest
50.

## The document

`sentinel-config`, version 1. Everything refers to everything else **by
name**, a folder by its path (`HQ/Server room`, empty for All hosts), and no
ids or secrets are in it, so that it can be read, compared, and imported
into another install ([files](#files)).

| Key | What |
| --- | --- |
| `format`, `version` | `sentinel-config`, 1. A higher version is refused |
| `time_periods` | As the API has them; `outside_of` is a name |
| `tag_groups` | With `choices` in order |
| `folders` | `inside` (path; null for All hosts), notes, `site`, `settings` set there, `tags` (group to choice). A folder comes after the one it is in |
| `host_groups` | `conditions`, and `hosts` picked by hand |
| `credentials` | Without secrets; `folders` and `host_groups` are where one may be used. `snmp.credentials` in settings holds names |
| `rules` | By rule set, in order |
| `channels` | Without secrets |
| `alert_texts` | `channel` null: every channel |
| `actions` | `conditions` and `steps` |

Conditions and steps are the API's with other keys: `folder_id: 7` becomes
`folder: "HQ"`, `ids` becomes `folders`, `hosts` or `host_groups`, and so on
(`PLACES` in `names.rs`). A new kind of condition or recipient that has an
id needs a line there. A new field in a document needs `#[serde(default)]`,
so older versions can still be read.

The ids behind the names are in a column of their own (`ids`). With them, a
folder renamed since is still the same folder; without them it would be
deleted and made again. What was deleted and made again is found by name.
Rules have no name: they are found by id, or as one that says the same.

## Going back

`Restore::run` works inside one transaction and calls the functions that
changes by hand go through (`Folders::update_in`, `actions::save_in` and
the other `..._in` functions, which take a connection and use a savepoint).
So the same checks hold and the audit log has every change.

- A step that is refused is noted (`kept`) and the rest goes on. A database
  failure stops everything.
- First things are added and changed, in the order in which they refer to
  each other; then what was made since is removed, the other way round.
  That is repeated until nothing moves: a name can be taken until the thing
  that has it is gone.
- The **preview is the real thing, rolled back**, so it cannot say
  something else than what then happens. `based_on` is a fingerprint of the
  configuration it was worked out for; `restore` answers 409 when that has
  changed.
- `channels::save_in` refuses to send a kept token to another server, also
  here. Otherwise an old version could be used to read a token.
- A credential made since is never removed: its secrets could not come back.
- It needs *Edit inventory*, *Manage settings* and *Manage credentials* everywhere, and a second
  step of the last 5 minutes. API tokens can look, not restore.

## Files

`share.rs`, `GET /config-versions/export`, `POST /config-versions/import` and
`/import/preview`. Help: `import-export.md`. A file is the same document,
whole or some `Section`s of it. With only some, the host groups, tag groups
and time periods they refer to come along (`only`).

An import is a `Restore` with `only_add` and no ids, so everything is found
by name:

- The file is first laid over what is here (`laid_over`): settings and tags of
  a folder, choices and picked hosts that it does not mention stay. Nothing is
  removed.
- Rules have no name. One that says the same as a rule here is that rule;
  others are added at the end of their set, so rules here win. Each is made
  once, also when a later round finds it written another way.
- Credentials and channels in a file (a downloaded version has them) are
  skipped. A file must not say where a credential may be used.
- The preview is the real thing, rolled back; `based_on` covers the file too.
- At most 1,000 things and 4 MB. Same permissions and second step as going
  back.

## Adding something to versions

1. Give it a struct in `doc.rs`, read it in `Captured::read`, and add it to
   `items`, `in_terms_of` (if it refers to other things) and `Part`.
2. Give it a `put` and a `remove` in `restore.rs`, and a place in `PARTS`.
3. Add it to `Section`, `only` and `read` in `share.rs`, or not, if it has
   secrets.
4. Add its audit actions to `ABOUT`, words to `web/src/audit/versions.ts`,
   and a line to the Help article.
