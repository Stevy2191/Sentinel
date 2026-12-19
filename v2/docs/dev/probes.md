# Probes (developer notes)

Two layers:

| Layer | Where | What |
| --- | --- | --- |
| Measurement | `crates/sentinel-probes` | Plain async checks that measure and report, no states: `resolve`, `icmp::Pinger::ping` -> `PingReport`, `tcp::check` -> `TcpReport` |
| Judgment | `crates/sentinel-server/src/probes.rs` | Scheduler `Probe` adapters: parse `services.params` (`PingParams`, `TcpParams`), run the check within the scheduler's timeout, and turn the report into a state, an output line and `Measured` values. `probes::all()` is registered in `main.rs`. `check_params(kind, params)` validates params per field (for the service API) |

User-facing: `help/ping-and-port-checks.md`. Tests: unit tests in both
files, and `the_real_tcp_probe_checks_a_local_port` in
`crates/sentinel-server/tests/scheduler.rs`.

## Adding a probe (D6, D7, later)

1. Measurement in `sentinel-probes` (new module), with tests against local
   servers (no internet in tests).
2. A `XxxParams` with `parse` (unknown keys are errors; defaults for unset
   keys) and `judge` in `probes.rs`, then a `Probe` impl, then register it
   in `all()` and add the kind to `check_params`.
3. Output: `STATE: <why, if not OK> <stats>.` in plain words. Device text is
   untrusted: pass it through `tcp::printable` (control characters out, at
   most 200 characters).
4. Values: metric names in snake case with units (`ms`, `%`).
5. Help article for the check.

## ICMP

surge-ping, one shared socket per IP version (opened on first use). It
tries an unprivileged datagram socket first (Linux `ping_group_range`),
then a raw socket (`CAP_NET_RAW`); if both fail, `PingError::NoPermission`
explains the fix and the check is UNKNOWN. With a datagram socket the
kernel sets the ICMP identifier, so every packet gets a sequence number
unique across concurrent pings (`Pinger.seq`). Requests go out `gap`
apart in parallel tasks; the timeout per reply is shrunk so the whole ping
fits the scheduler's limit. Jitter is the mean absolute difference of
consecutive round trips (RFC 3550, unsmoothed).

Host check: only "no replies" is CRITICAL (DOWN); thresholds apply to ping
*services*.

## TCP

Connect, then optionally TLS (rustls with the aws-lc-rs provider; the
platform verifier, or `AcceptAny` when `tls_verify` is false, which still
checks handshake signatures), then optionally send and read up to 8 KiB
until the expected text appears, the peer closes, or time runs out. With
nothing sent or expected the check is connect-only. Escapes `\r \n \t \\`
in `send`/`expect`.

## Deployment note (G2)

Docker sets `net.ipv4.ping_group_range` to allow all groups inside
containers by default, so the image needs no capability. The .deb/.rpm
packages (phase 4) must set the sysctl or `AmbientCapabilities=CAP_NET_RAW`
in the systemd unit.
