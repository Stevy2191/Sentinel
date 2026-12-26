# The agent (developer notes, phase 5)

`crates/sentinel-agent` is one small program for Linux and Windows. What it
will do is in the [phase 5 plan](../plans/phase-5-servers.md); this page
grows with it.

## Builds (P5-A2)

| System | Target | Notes |
| --- | --- | --- |
| Linux amd64 | `x86_64-unknown-linux-musl` | One static program, the same for every distribution |
| Linux arm64 | `aarch64-unknown-linux-musl` | The same; built and tested on a real ARM machine in CI |
| Windows amd64 | `x86_64-pc-windows-msvc` | Server 2016 and newer. The C runtime is inside (`.cargo/config.toml`), so nothing has to be installed first |

`.github/workflows/v2-agent.yml` runs clippy and the tests on all three, builds
the release program and runs `scripts/check-agent.sh` on it: it starts, is at
most 12 MB and needs no libraries of the system. The programs are kept for a
week as artifacts of the run, to try out.

From a Linux machine, without Windows:

```
rustup target add x86_64-unknown-linux-musl x86_64-pc-windows-msvc
cargo test -p sentinel-agent --target x86_64-unknown-linux-musl
cargo clippy -p sentinel-agent -p sentinel-winapi --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```

The last one checks the Windows code without building a program. It stops
working once a dependency has C code in it.

## `unsafe` and Windows

`unsafe` is forbidden in the workspace. Windows has calls without a safe
wrapper, so `crates/sentinel-winapi` is the one exception, with rules of its
own that clippy enforces: every block says why it is sound, and holds one
call. Its test `every_other_crate_takes_the_workspace_lints` fails when
another crate leaves out the workspace's lints.

Put something there only when neither the standard library nor a safe crate
has it. A function there returns plain values; what they mean is decided in
the agent, where it can be tested on Linux too.

## Own use

`usage::own()` says what processor time and memory the agent uses itself. The
budget (under 2 % CPU, under 64 MB) is kept with it.

## How agent and server speak (P5-A3)

`sentinel_core::agent`, used by both sides, so that they always agree.
`frame.rs` is the envelope and `messages.rs` what is inside. The agent asks
over HTTPS and the server answers; the server never calls.

| Agent sends | Number | Server answers with |
| --- | --- | --- |
| `Enroll`: install token, version, what machine it is | 1 | `Enrolled`: settings |
| `Report`: values now, once a minute the averages, own use | 2 | `Taken`: how fast late reports may come |
| `Late`: reports from while the server was away | 3 | `Taken` |
| `Wait`: which settings it has | 4 | `ToDo`: new settings, things to do |

Every answer is an `Answer`: `ok` with the above, `waiting` (for approval),
`later` (busy, keep it) or `refused` with a reason.

### The envelope

A frame is the body of the request and of the answer: 64 bytes that say who,
what, which one and when, then JSON (packed from 1 KB on), then an Ed25519
signature. The layout is at the top of `frame.rs`. It does not depend on HTTP
headers, which a proxy may change, and is the same on disk while it waits.

- The signature covers the **receiver's key** too, which is not in the frame.
  A report for one server means nothing to another.
- An answer is signed by the server and repeats the run and number of what it
  answers. So nobody in between can make one up, or use an old one again.
- The order in which to read is part of the types. `Unverified::parse` gives
  what a frame **claims**, enough to look the agent up. `verify` checks the
  signature. Then the caller checks that the agent is trusted and the number
  is new, and only then calls `read`, which unpacks.

### Run and number

The number goes up with every message. `run` is made up at each start of the
agent. The number alone would not find two copies of one machine for sure: when
both count from the clock they both go up. With `run`, a run that comes back
after another one began means that two are alive. The rules for the server
(B1, B2):

| What comes | What it is |
| --- | --- |
| A number that is not above the last one of its kind of request | Sent again by someone: refused, `old_number` |
| A new run, higher number | The agent restarted, or its machine went back to a snapshot |
| An earlier run, higher number | **Two machines with one key**: both wait for a person |

The agent takes the clock in milliseconds as its number, or one more than the
last when that is higher. So it can lose its memory of the last one without
being locked out. `Wait` counts apart from the others, because it is open while
reports go by.

A machine copied while it runs, memory and all, has the same run twice. Its
name, UUID and network cards are what can tell those apart.

### Older and newer

A new field gets `#[serde(default)]`; a field nobody knows is skipped; a word
nobody knows reads as `Unknown`. So agent and server may differ in version, and
`PROTOCOL` stays at 1. Raise it only for a change that breaks this, and keep
`OLDEST_PROTOCOL` until no agent speaks the old one. The server answers in the
protocol it was asked in. `the_format_stays_as_it_is` fails when the bytes
change.

### Limits

1 MB for a frame, 8 MB unpacked (it stops there, whatever the frame says),
10,000 values in a report, 120 late reports at once. Numbers must be finite.
Both sides check, before sending and after reading; the agent checks its server
too. `random_content_never_panics` changes good messages at random, 20,000
times with a fixed seed.

## Not here yet

Keys on disk, enrollment, the requests themselves and everything the agent
measures: B1 and later.
