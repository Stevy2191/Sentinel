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
