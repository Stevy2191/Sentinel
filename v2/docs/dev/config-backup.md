# Configuration backup (developer notes, P4-G)

## Signing in (G1)

`crates/sentinel-ssh` is the only crate that signs in to devices, on
[russh](https://docs.rs/russh). `tests/fixed.rs` fails when another crate uses russh, or
when a command is added.

```rust
let device = Device { to, known: Some(&key), old_encryption: false, limits: Limits::default() };
let answer = read_config(&device, &login, System::CiscoIos).await;
// answer.key: who it was; answer.got: the text, or why not
```

**Commands are an enum** (`commands.rs`). None takes text from anywhere: no
setting, profile, import or API can make Sentinel type something. A new one is
a review of what it does on every system.

It uses a terminal (`pty` and `shell`) like a person, since not every device
has `exec`. `screen.rs` turns the bytes into lines: backspaces that wipe "--More--",
escape sequences, characters nobody can see. The prompt is learned after the
sign-in and has to come twice; a command is done when the same prompt stands
alone and nothing follows for 400 ms.

| System | What is typed |
| --- | --- |
| Cisco IOS, IOS-XE | `enable` if there is an enable password, `terminal length 0`, `show privilege`, then `show running-config`, or `show running-config view full` below level 15 |
| FortiGate, FortiSwitch | `show`, and space at each page |
| EdgeSwitch | `enable`, `terminal length 0`, `show running-config` |

**Half a configuration is never one.** `session::whole` wants the
beginning, some lines in between and the end of each system. A Cisco user below
level 15 gets a short text that ends with `end` like a whole one.

### Who the device is

The host key is remembered at the first sign-in that worked (`ssh_keys`,
migration 0170, `crate::ssh::note`). With another key, the connection ends before
the user name is sent, `SshError::KeyChanged` says which it was, and the audit
log has `ssh.key_changed`. A person takes the new one
(`store::ssh_keys::accept`). The kind of key that is known is asked for first, so a
device that gets a second kind stays the same.

A host that a rule of the discovery added, and that has no key yet, is `unmet`: the
Copier does not sign in there by itself, as the password would go to whatever
answers. `POST /hosts/{id}/config/copy` is a person who says that it is fine; `POST
/configs/copy` leaves such hosts out.

### Encryption

`algorithms.rs` has two lists. The old one (SHA-1 key exchange, CBC, 3DES,
HMAC-SHA1, RSA with SHA-1) is only offered where `ssh.old_encryption` is on, after
the new ones. russh needs RSA keys of 1024 bits or more, and no SSH version 1.

### Credentials

Kind `ssh` in [credentials.md](credentials.md). `Places::usable_of(eval, host,
SSH_SETTING)` says which may go to a host.

## Copies (G2, G3)

`crates/sentinel-configs` is pure: `clean` takes out what changes by itself, `diff`
compares, `secrets` blanks out, `rules` matches. The server keeps, asks and
tells (`crates/sentinel-server/src/configs/`):

| File | Does |
| --- | --- |
| `plan.rs` | For each host: is it on, what does it run (`config.system`, else its device profile), which credentials. `CopyState` comes from that and `config_copies` |
| `mod.rs` | `Copier`: 8 devices at once, those somebody waits for first. Each runs once after 1:00 (time zone of the top folder), a new one at once, except one that a rule added (`CopyHost::unmet`): that waits until a person asks |
| `session.rs` | `signed_in`: finds the address, tries the credentials, one session at a time per device. Ping and traceroute from a device use it, too ([network-tools](network-tools.md)) |
| `kept.rs` | A version: cleaned text, zlib, sealed with context `device-config:{host}`. The same as the newest only moves its `seen_at` |
| `rules.rs` | Rules against the newest version of each device |
| `told.rs` | The three checks |

A Copier that ends in the middle leaves `running`; the next start takes it up again.
Another credential is tried only if this one was the trouble (refused, wrong
enable password), never when the device cannot be reached or has another key.
`POST …/copy` with `own_credential` keeps that id in `config_copies` until the copy begins
(`ask_with`, `begins`). It is used once, never at night, and how it goes does not count
for the night ([credentials.md](credentials.md#a-persons-own)).
With `SENTINEL_CHECKS=off` only what a person asks for is copied.

A FortiGate encrypts its `ENC` values anew each time it shows them, so they do not count when
two versions are compared. A changed password there makes no version.

The checks are services of kind `config`, made and removed by `told::tell` (as
with `group` and `date`), so problems, alerts and downtimes work as for any other. A change
is *Information* for 15 minutes. Only nightly failures count towards the 3 nights.

## Rules (G4)

`config_rules` hold lines with `*`, or expressions of the `regex` crate (no
backtracking, limited size). `config_results` has the outcome per host and rule, with
the version and the `revision` of the rule it was made for; `unchecked` finds what is out of
date. Saving a rule waits up to 3 seconds for the results; the Copier does the rest.

An EdgeSwitch's `show running-config` leaves out what is at its default, so a "must have" rule
fails on a good one. Telnet is off by default since firmware 1.7.4 (before: on, and off
gave `no ip telnet server enable`); the SNTP client is on with two servers of Ubiquiti. Seen
on 1.12.2: neither has a line. Migration 0182 has the two rules look for the line that says otherwise. The lines
it looks for follow from the defaults and were not yet seen on a device with Telnet on or SNTP off.

Rules are not part of [earlier versions](config-versions.md): the audit log has
their changes, and backups have them.

## API and pages (G5)

`src/api/configs.rs`. Seeing the host is enough for everything with secrets blanked out;
`POST …/original` takes `configs.view` and `require_recent_mfa`. `web/src/configs/` has
the host's tab, `pages/ConfigBackup.tsx` the overview.

## Trying it without a device

```
cargo run -p sentinel-simdevice -- ssh 127.0.0.1:2222 cisco /tmp/switch.txt
```

is a switch for a running Sentinel: user `sentinel`, password `example-password`. Edit
the file and copy again to see a change, as `web/e2e/config-backup.changes.spec.ts` does.

In tests, `sentinel_simdevice::ssh` is a device with a command line, a pager and four
made-up configurations (`crates/sentinel-simdevice/configs/`):

```rust
let switch = serve_ssh(Cli { level: 3, full: true, ..Cli::cisco() }, host_key(false)?).await?;
// sign in to switch.addr, then look at switch.seen().typed
```

`old` gives it only the encryption of 2010, `questions` asks for the password
instead of taking it, `cut` hangs up in the middle, `mute` never answers.
