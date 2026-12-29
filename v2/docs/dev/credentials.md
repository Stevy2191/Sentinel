# Credentials (developer notes, P3-B1, P4-G1)

Sign-ins for devices. Code: `crate::credentials`,
`sentinel_store::credentials`, migration 0065, `src/api/credentials.rs`.
Tests: `tests/credentials.rs`.
Page: `web/src/pages/Credentials.tsx` and `web/src/credentials/`, tested in
`web/e2e/credentials.changes.spec.ts`. User-facing: `v2/help/credentials.md`.

## Two questions

| Question | Where the answer is |
| --- | --- |
| Which ones does a host try, in which order? | The inherited settings `snmp.credentials` and `ssh.credentials`, lists of ids (at most 5): host, then rule, then folder |
| Where may one be sent at all? | Its **places** (`credential_places`): folders with all below them, and host groups |

**Only `Places::usable` and `usable_of` say what may be sent to a host.** They take the
list and drop what is not meant for this host. Whoever may add a host can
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
| `ssh` | `user`, `sign_in` (`password` or `key`), `enable`, `public_key` | `password` or `private_key`, `enable_password` |
| `web` | Reserved; the API refuses it | |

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
| `GET /credentials/choices` | For the setting's picker; needs `inventory.edit`. `?for=ssh` for `ssh.credentials`, else SNMP |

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

or `"kind": "snmp_v2c", "community": "..."`, or `"kind": "ssh", "user": "...",
"sign_in": "key", "private_key": "...", "enable": false`. Folder 1 is everywhere. The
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

## Trying one

`POST /credentials/test` reads the name and description of a host's device:

```json
{"host_id": 7, "credential_id": 3}
{"host_id": 7, "credential": {"name": "", "kind": "snmp_v2c", "community": "...", "folders": [1]}}
{"host_id": 7, "credential_id": 3, "credential": {"...": "as in PUT, secrets left out are the saved ones"}}
```

It answers 200 whether it worked or not:

```json
{"ok": true, "message": "core-sw-01 accepts it.", "address": "10.20.0.1:161", "time_ms": 12.4,
 "name": "core-sw-01", "description": "EdgeSwitch 48-Port 500W, 1.9.3"}
```

For `ssh`, it signs in at `ssh.port`, takes the name from the prompt and
remembers who answered ([config-backup.md](config-backup.md)). With `ok: false`, `message` says what is wrong and the last three are null. The
address and `snmp.port` are the host's, never from the request, and the host
must be in one of the credential's places (422 on `host_id` otherwise). A
`credential` in the request asks for a recent second step, as saving it would:
its places say where a saved secret goes. It needs no name.

Only a try of a saved credential as it is, and every poll, fill `last_worked`
and `last_failed` (`store::worked`, `store::failed`). New secrets clear both.
Tries are in the audit log as `credential.test`.

## A person's own

SSH only, in tables of their own (migration 0230) so that no list, setting, version or
export of the shared ones can reach them. Code: `crate::own_credentials`,
`sentinel_store::user_credentials`, `src/api/own_credentials.rs`. Tests: `own_credentials_*` and
`a_copy_with_ones_own` in `tests/configs.rs`. Page: `web/src/own-credentials/` and
`pages/ProfileCredentials.tsx`, tested in `e2e/own-credentials.changes.spec.ts`.
User-facing: `v2/help/your-credentials.md`.

| Request | What |
| --- | --- |
| `GET /own-credentials` | The caller's |
| `POST /own-credentials`, `PUT`, `DELETE /own-credentials/{id}` | Change them; the first two ask for a recent second step. At most 20 |
| `POST /own-credentials/test` | `{host_id, credential_id?, credential?, device_key?}`, answers like the test above. Needs *Use tools* or *Work on problems* on the host |
| `POST /tools/runs` | `from.own_credential`, `from.device_key` |
| `POST /hosts/{id}/config/copy` | `{own_credential, device_key}` |

All need a session (`Caller::require_person`): API tokens get 403. They are sealed for
`user-credential:<user>:<id>`.

**`own_credentials::meet` decides whether a device may get one.** It compares the key that
Sentinel knows for the host (`ssh_keys`) with the one this person said yes to
(`user_devices`). Where none is known, `sentinel_ssh::identity` asks the device, without a user name or
password. Unless they are the same, the answer is 409 `unknown_device` with `host`, `address`, `kind`,
`fingerprint` and `changed` in `fields`. The same request with that fingerprint as
`device_key` says yes, and asks for a recent second step. The sign-in itself then takes no
other key (`Before::must_be`). In the web app, `useMeetDevice` does the asking.

`user_credentials::forget` deletes all of a person's when somebody else sets their password, and
when a reset link does.

## In the web app

- The setting's editor is `CredentialOrder`, one of the kinds of `SettingField`
  (`inventory/SettingDialog.tsx`), so folders, hosts, rules and bulk edit all
  have it. The first two pass `at`, which asks `choices` for that place.
- `settingText` takes the names from `useCredentialNames`. Without them, as in
  the audit log, it says "credential 3".
- `TestCredential` sends the form as `credential` only while it has changes.
  A result is shown only for exactly what was tried.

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
