# Credentials (developer notes, P3-B1)

Sign-ins for devices. Code: `crate::credentials`,
`sentinel_store::credentials`, migration 0065, `src/api/credentials.rs`.
Tests: `tests/credentials.rs`. The page and the Help article come with H1.

## Two questions

| Question | Where the answer is |
| --- | --- |
| Which ones does a host try, in which order? | The inherited setting `snmp.credentials`, a list of ids (at most 5): host, then rule, then folder |
| Where may one be sent at all? | Its **places** (`credential_places`): folders with all below them, and host groups |

**Only `Places::usable` says what may be sent to a host.** It takes the
list and drops what is not meant for this host. Whoever may add a host can
give it any address, their own computer's too, and would read the community
there. Never use the setting by itself.

Choosing one where it cannot be used is refused at once
(`refused_in_folder`, `refused_on_hosts`), so that people notice. That check
is for people; hosts move and groups change, so `usable` decides each time. A
rule takes any credential, since it can match hosts everywhere.

## Kinds

| Kind | Shown (`settings`) | Secret (`secrets`) |
| --- | --- | --- |
| `snmp_v1`, `snmp_v2c` | | `community` |
| `snmp_v3` | `user`, `auth`, `privacy` | `auth_password`, `privacy_password` |
| `ssh`, `web` | Reserved for phase 4; the API refuses them | |

`auth`: `sha1`, `sha224`, `sha256` (default), `sha384`, `sha512`. `privacy`:
`none`, `aes128` (default), `aes192`, `aes256`, and `aes192c`, `aes256c` for
devices that make the longer keys Cisco's way. MD5 and DES are not offered.

Secrets are one JSON object, sealed for `credential:<id>`. They go in and
never come out: a view lists only which are saved (`secrets_set`). In a
change, a secret that is left out stays.

## API

Everything needs `credentials.manage` and access to every site, except
`choices`. Changes also ask for a second step of the last 5 minutes, because
whoever sets a place can have a secret sent there.

| Request | What |
| --- | --- |
| `GET /credentials` | All, by name |
| `POST /credentials`, `PUT /credentials/{id}` | Make or change one |
| `GET /credentials/{id}` | One |
| `DELETE /credentials/{id}` | 409 with where it is used, if it is |
| `GET /credentials/choices` | For the setting's picker; needs `inventory.edit` |

`POST` and `PUT` take:

```json
{
  "name": "network-ro", "kind": "snmp_v3",
  "user": "sentinel",
  "auth": "sha256", "auth_password": "...",
  "privacy": "aes256", "privacy_password": "...",
  "folders": [1], "host_groups": []
}
```

or `"kind": "snmp_v2c", "community": "..."`. Folder 1 is everywhere. The
answer:

```json
{
  "id": 3, "name": "network-ro", "kind": "snmp_v3",
  "user": "sentinel", "auth": "sha256", "privacy": "aes256",
  "encrypted": true,
  "secrets_set": ["auth_password", "privacy_password"],
  "folders": [{"id": 1, "name": "All hosts"}], "host_groups": [],
  "used_by": ["the folder All hosts"], "hosts": 512,
  "last_worked": {"at": "2026-12-24T15:04:05Z", "host": {"id": 7, "name": "core-sw-01"}, "error": null},
  "last_failed": null
}
```

`hosts` counts those that try it. `choices` answers
`[{"id", "name", "kind", "allowed"}]`. With `?folder_id=` or `?host_id=`,
`allowed` is `yes`, `some` (only some of the folder's hosts) or `no`: show
those with `no` grayed out, the server refuses them. Someone limited to some
sites gets only what can be used there. The choice is saved as any setting:
`PUT /folders/{id}/settings/snmp.credentials` with `{"value": [3, 5]}`, the
same on `/hosts/{id}`, or in a rule of the set `access.snmp`. `snmp.port` is
in that set too.

Trying one on a device (`POST /credentials/test`) comes with B2, which also
fills `last_worked` and `last_failed`; new secrets clear both.

## Deleting

A credential that a setting names cannot be deleted. `check_value` holds the
rows it saw (`FOR KEY SHARE`) until its transaction ends, and `delete` locks
the row first, so the two cannot pass each other. A folder or host group that
is a place cannot be deleted either.

## Versions

A version has credentials by name without their secrets, and the setting
with names ([config-versions.md](config-versions.md)). Going back changes the
name, user and places of one that is still there. It cannot bring back a
deleted one, and never deletes one.
