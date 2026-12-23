# Configuration, settings and secrets (developer notes)

Admin-facing reference: `v2/help/configuration.md`. Code:
`crates/sentinel-server/src/{config,settings,secrets}.rs`,
`crates/sentinel-store/src/settings.rs`.

## Startup order (`main.rs`)

1. `Config::from_env()`: every env problem collected and reported at once.
   Unknown `SENTINEL_*` variables are logged as warnings
   (`SENTINEL_TEST_*` are ignored).
2. `load_or_create_key()`: the master key, from `SENTINEL_SECRET_KEY` or
   `<SENTINEL_SECRETS_DIR>/master.key` (generated on first start).
3. Database connect and migrate (see `database.md`).
4. `Settings::check_key()`: compares the key's fingerprint with
   `secrets.key_id` in `settings`; refuses a different key.
5. `Settings::apply_seeds()`: env values seed settings that have no value.
6. Listen.

## Environment config

- Add a variable: add it to `VARS` in `config.rs`, parse it in
  `Config::from_vars` (push to `errors`, don't return early), document it
  in `help/configuration.md`.
- Anything holding a secret is a `SecretString` and supports a `_FILE`
  variant through `secret_var`. `Config`'s `Debug` must never show it
  (test: `secrets_are_never_printed`).
- Error messages name the variable and the accepted values, and never
  echo a secret's value.

## Settings

- Every setting is a `SettingDef` in `settings::REGISTRY`: key, optional
  seeding env var, `Kind` (Url, Text(max), Port, Bool), default, `secret`.
- **Env seeds once, the stored value wins**: `seed_setting` is
  `INSERT ... ON CONFLICT DO NOTHING`. `reset` deletes the row, so the
  default applies and the next start can seed again.
- **Resolve per use**: call `Settings::get(def)` where the value is needed;
  never copy a setting into a struct at construction.
- Secret settings are stored as `{"sealed": "<base64>"}` and only read via
  `get_secret` / written via `set_secret`; `get`/`set` refuse them
  (`SettingsError::Misuse`). The UI shows "set" via `is_secret_set`.
- A test fails if a registry key or env var is missing from
  `help/configuration.md`.
- `set`, `set_secret` and `reset` take the `Actor` and `Origin` and record
  the change (see `audit-log.md`).

## Secrets at rest

- Master key: 32 random bytes (`getrandom`), held in `Zeroizing` memory,
  redacted `Debug`. Key file: base64 + newline, mode 0600 in a 0700 folder,
  written to a random temp name, fsynced, then hard-linked into place
  (atomic; concurrent first starts agree on one key). A key file readable
  by group or others is refused.
- Key fingerprint (`key_id`): first 8 bytes of
  SHA-256(`"sentinel key id\0"` || key), as 16 hex characters.
- Sealed format v1: `0x01 | key_id (8) | nonce (12) | AES-256-GCM
  ciphertext + tag (16)`. Nonces are random per seal.
- Associated data binds each value to a **context** string, e.g.
  `setting:smtp.password`, `credential:<id>:password`: a ciphertext moved to
  another row or field does not decrypt. Pick the context from the stable
  identity of where the value lives, never from something editable like a
  name.
- `KeyRing::open` refuses values sealed with another key id (the hook for
  key rotation later: a ring with several keys, sealing with the newest).
