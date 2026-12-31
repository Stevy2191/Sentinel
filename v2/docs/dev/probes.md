# Probes (developer notes)

Two layers:

| Layer | Where | What |
| --- | --- | --- |
| Measurement | `crates/sentinel-probes` | Plain async checks that measure and report, no states: `resolve`, `icmp::Pinger::ping` -> `PingReport`, `tcp::check` -> `TcpReport`, `http::HttpClient::send` -> `HttpReport`, `cert::check` -> `CertReport`, `dns::lookup` -> `DnsReport`, `dns::serials`, `domain::DomainClient::expiry` -> `DomainReport` |
| Judgment | `crates/sentinel-server/src/probes.rs` | Scheduler `Probe` adapters: parse `services.params` (`PingParams`, `TcpParams`, `HttpParams`, `TlsParams`, `DnsParams`, `DomainParams`), run the check within the scheduler's timeout, and turn the report into a state, an output line and `Measured` values. `probes::all()` is registered in `main.rs`. `check_params(kind, params)` validates params per field (for the service API) |

User-facing: `help/ping-and-port-checks.md`, `help/website-checks.md`,
`help/certificate-checks.md`, `help/dns-checks.md`, `help/domain-expiry.md`.
Tests: unit tests in both files, and `the_real_tcp_probe_checks_a_local_port`,
`the_real_http_probe_checks_a_local_site` and
`the_real_certificate_probe_reads_a_local_certificate`,
`the_real_dns_probe_asks_a_chosen_server` in
`crates/sentinel-server/tests/scheduler.rs`.

## Adding a probe

See [adding-a-probe.md](adding-a-probe.md): a worked example with a checklist.

## Name lookups

Everything that connects goes through `names::lookup` (ping, port and
certificate checks and the host tools through `resolve`; the website and
domain expiry clients through the `ExactNames` reqwest resolver, which
covers redirects too). A name with a dot is looked up with a final dot, so
the server's search domains never apply: with a wildcard record in the
search domain, `example.org` without an address would otherwise become
`example.org.example.org` and look up. Short names (`nas`) still get the
search domains. glibc does not find a name with a final dot in the hosts
file, so `/etc/hosts` is read first. New probes must use `resolve` or
`ExactNames`, never `lookup_host` or `TcpStream::connect` with a name.

## ICMP

surge-ping, one socket per ping (`Pinger::client`). It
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

### Sockets do not outlive a check

A firewall keeps a session for each ping identifier and each UDP source port. When a VPN
goes down, it sends what was for the other site to the internet, and with address
translation. As long as packets of that session come, it stays, also after the VPN is back,
and a check sends them every minute. Until 2026-12-31 all pings and all SNMP went out of
one socket each, so a site stayed down until Sentinel was restarted, while anything that
opened a new connection got through.

So a ping with an unprivileged socket and an SNMP poll each open one and close it. A raw
socket is shared: there each packet has an identifier of its own (`PingIdentifier`), and
each such socket gets the answers to all others.

To see it: three network namespaces with a router in between that has two ways out, one of
them with `snat to`. Take the good route away, run `conntrack -F`, ping, put the route back.

That takes more files at once, so `room_for_sockets` lifts the soft limit of open files to
the hard one at start; Docker's own soft limit can be 1,024.

### Latency

`Latency` uses the same pinger for 20 pings over 50 seconds and judges the
median, see [latency.md](latency.md).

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
  `services.params` is plain JSONB. Sign-in (D6c) uses `auth` (`basic`
  needs `username` and the sealed `password`, `bearer` the sealed
  `token`) and `client_cert` (with the sealed `client_key`); see
  "Secrets" in `docs/dev/services.md`. Sign-in needs an https URL (checked
  in settings and again in `HttpClient::send`). A client certificate gets
  a one-off reqwest client (`identity` is per client), not the pooled
  ones. reqwest drops `Authorization` on redirects to another host.
- Order of tests in `judge`: status codes, keyword, keyword_absent, JSON
  path/equals, then response time. The first failure is CRITICAL with
  `but <why>`; slow is WARNING/CRITICAL by `warn_ms`/`crit_ms`.
- `HttpError::Invalid` is UNKNOWN (bad settings); all other errors are
  CRITICAL.
- Values: `response_time` (ms), `status_code`, `size` (B).

## TLS certificate (D6b)

One handshake (rustls, aws-lc-rs). The client config uses a `Capture`
verifier: it asks the real verifier (`rustls-platform-verifier`, built
once in a `OnceLock`; or a `WebPkiServerVerifier` over given roots in
tests, `Trust::Roots`), stores the chain and the verdict, and returns OK
so the handshake completes and an expired, untrusted or wrong-name
certificate can still be read. Handshake signatures are delegated to the
real verifier, so the peer must hold the key. Nothing is sent after the
handshake; the connection is dropped.

The leaf is parsed with x509-parser (`cert::read`): validity, subject and
issuer common names, SAN DNS names and IPs, key type and size, signature
algorithm. Key sizes are computed by hand (`rsa_bits`, `ec_bits`) because
x509-parser's `key_size` is unreliable for EC points. Weak flags: RSA <
2048, EC < 256, DSA, MD2/MD5/SHA-1 signatures. rustls only offers TLS 1.2
and 1.3, so servers limited to TLS 1.0/1.1 fail the handshake (documented
in Help); detecting them would need another TLS stack.

`TlsParams::judge(report, now)`: expired -> CRITICAL; chain error with
`check_chain` -> CRITICAL; then `crit_days`/`warn_days`; then weak flags
-> WARNING. Days left are whole days, floored. The verdict depends only on
the certificate seen now, so a renewal clears the problem and the next
expiry warns again (#27). Values: `days_left` (d), `handshake_time` (ms).

## DNS (D7a)

hickory-resolver 0.26 (tokio, system config; no DNS-over-TLS features).
A resolver is built per check with `cache_size = 0`, one attempt, the
hosts file ignored, and either the system's servers or the chosen
`server` (UDP then TCP). Names are sent absolute (a final dot), so search
domains never apply; for PTR an IP becomes its reverse name.

Answers are filtered to the asked type (a CNAME chain's intermediate
records are dropped) and written as text by `dns::text`: names without
the final dot, MX `pref exchange`, SRV `prio weight port target`, SOA
`mname rname serial`. `DnsParams::judge` compares expected values with
`dns_norm` (lowercase, no final dot, single spaces).

Errors: NXDOMAIN and "no records" (NODATA) are CRITICAL with their own
words; timeouts and server failures CRITICAL; an invalid name UNKNOWN.

`dns::serials(query, ns_port)`: NS of the zone through the chosen or
system resolver, A of each NS (first 8), then SOA from each NS directly
with recursion off. Port 53 in production; tests run two tiny servers on
127.0.0.1 and 127.0.0.2 with one port (`dns::testing::serve`, a UDP
responder built on hickory-proto). Different serials or a server that
does not answer is WARNING, never CRITICAL (secondaries lag briefly after
a change).

## Domain expiry (D7b)

`domain::DomainClient` (one per server, in the `Domain` probe) keeps
IANA's RDAP bootstrap file (`data.iana.org/rdap/dns.json`) for 24 h and
picks the service of the longest matching TLD suffix. RDAP: GET
`{base}domain/{name}`, expiry from the `expiration` event, registrar from
the `registrar` entity's vCard `fn`. 404 = `NotFound`; no event = `NoDate`
(neither falls back). No RDAP service, or any other RDAP failure: WHOIS
over TCP 43, asking `whois.iana.org` for the `refer:` server, then that
server; the date comes from the first of `EXPIRY_KEYS`, "not found"
phrases give `NotFound`. Answers are capped at 256 KiB; `parse_date`
takes RFC 3339 and common Y-M-D / D-Mon-Y forms (midnight UTC).

`DomainParams::domain_for` defaults to the last two labels of the host's
name (no public suffix list: `co.uk` style domains need `domain` set).
Every lookup error is UNKNOWN, never CRITICAL. `ProbeKind::min_timing`
floors the interval at 12 h and the retry at 1 h, applied in
`scheduler::specs` and in the stale sweep (so a domain check is stale
after 3 x 12 h, not 3 minutes). Tests use local HTTP and WHOIS servers through
`DomainClient::with`.

## Deployment note (G2)

Docker sets `net.ipv4.ping_group_range` to allow all groups inside
containers by default, so the image needs no capability. The .deb/.rpm
packages (Later) must set the sysctl or `AmbientCapabilities=CAP_NET_RAW`
in the systemd unit.
