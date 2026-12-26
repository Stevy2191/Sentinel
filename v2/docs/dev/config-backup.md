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

### Encryption

`algorithms.rs` has two lists. The old one (SHA-1 key exchange, CBC, 3DES,
HMAC-SHA1, RSA with SHA-1) is only offered where `ssh.old_encryption` is on, after
the new ones. russh needs RSA keys of 1024 bits or more, and no SSH version 1.

### Credentials

Kind `ssh` in [credentials.md](credentials.md). `Places::usable_of(eval, host,
SSH_SETTING)` says which may go to a host.

## Trying it without a device

`sentinel_simdevice::ssh` is a device with a command line, a pager and four
made-up configurations (`crates/sentinel-simdevice/configs/`):

```rust
let switch = serve_ssh(Cli { level: 3, full: true, ..Cli::cisco() }, host_key(false)?).await?;
// sign in to switch.addr, then look at switch.seen().typed
```

`old` gives it only the encryption of 2010, `questions` asks for the password
instead of taking it, `cut` hangs up in the middle, `mute` never answers.
