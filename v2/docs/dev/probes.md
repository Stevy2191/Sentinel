# Probes (developer notes)

Two layers:

| Layer | Where | What |
| --- | --- | --- |
| Measurement | `crates/sentinel-probes` | Plain async checks that measure and report, no states: `resolve`, `icmp::Pinger::ping` -> `PingReport`, `tcp::check` -> `TcpReport`, `http::HttpClient::send` -> `HttpReport` |
| Judgment | `crates/sentinel-server/src/probes.rs` | Scheduler `Probe` adapters: parse `services.params` (`PingParams`, `TcpParams`, `HttpParams`), run the check within the scheduler's timeout, and turn the report into a state, an output line and `Measured` values. `probes::all()` is registered in `main.rs`. `check_params(kind, params)` validates params per field (for the service API) |

User-facing: `help/ping-and-port-checks.md`, `help/website-checks.md`.
Tests: unit tests in both files, and `the_real_tcp_probe_checks_a_local_port`
and `the_real_http_probe_checks_a_local_site` in
`crates/sentinel-server/tests/scheduler.rs`.

## Adding a probe (D6b, D7, later)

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

## HTTP(S) (D6a)

reqwest (rustls). `HttpClient` holds four clients (certificate check on/off
x follow redirects on/off) so connection pools and TLS settings are shared
across checks; it ignores proxy environment variables (`no_proxy()`) so a
check measures the site, not a proxy. The body is read in chunks up to
`BODY_LIMIT` (1 MiB); `truncated` says there was more. `json_path` is a
small dotted path with `[n]` indexes (no quoted keys, no filters).

`HttpParams` (judgment):

- `url` is a full http(s) URL or a path; a path becomes
  `https://<target><path>` (IPv6 targets bracketed). URLs with user info
  are refused.
- Headers that look like secrets (`secret_header`: Authorization, Cookie,
  names containing token/key/secret/password/auth) are refused, because
  `services.params` is plain JSONB. Sign-in comes in D6c with sealed
  secret params.
- Order of tests in `judge`: status codes, keyword, keyword_absent, JSON
  path/equals, then response time. The first failure is CRITICAL with
  `but <why>`; slow is WARNING/CRITICAL by `warn_ms`/`crit_ms`.
- `HttpError::Invalid` is UNKNOWN (bad settings); all other errors are
  CRITICAL.
- Values: `response_time` (ms), `status_code`, `size` (B).

## Deployment note (G2)

Docker sets `net.ipv4.ping_group_range` to allow all groups inside
containers by default, so the image needs no capability. The .deb/.rpm
packages (phase 4) must set the sysctl or `AmbientCapabilities=CAP_NET_RAW`
in the systemd unit.
