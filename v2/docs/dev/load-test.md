# Load test (developer notes, G1)

`crates/sentinel-loadtest` is a small command-line tool to put a test
server under the phase 1 target load: 300 hosts and 20,000 services.
Never point it at a production server: it adds thousands of hosts.

## Running it

You need a test server with checks on, an API token (`sntl_...`, scope
Admin so `report` can read System health) and, for CPU and memory, the
server's process id on the same machine.

```
cargo build --release -p sentinel-server -p sentinel-loadtest
L=target/release/sentinel-loadtest
$L targets &                                   # TCP 21000-21099 and HTTP 20999 on 127.0.0.1
$L seed --url http://127.0.0.1:3000 --token sntl_... --hosts 300 --services 20000
$L push --url http://127.0.0.1:3000 &          # 1,000 push checks, a ping each every 5 min
$L report --url http://127.0.0.1:3000 --token sntl_... --minutes 4320 --pid $(pgrep -f sentinel-server)
$L cleanup --url http://127.0.0.1:3000 --token sntl_...
rm pushes.txt                                  # holds the push URLs (secrets)
```

`seed` adds hosts `lt-0000` to `lt-0299`, all at `--address` (default
127.0.0.1, where `targets` listens), each with 67 services: 5 % push,
30 % HTTP (`/t/N` answers after N mod 50 ms), the rest TCP (banner
`220`, checked with `expect`). Every host also has its ICMP host check.
`--first N` resumes an interrupted seed. With the server in Docker, run
`targets` where the container can reach it and pass that `--address`.

`report` samples `GET /api/v2/system/health` (poll lag p50/p95/p99,
checks per second, results per minute, queue, refused, write errors,
database and metrics size) and `/proc/PID` (CPU, resident memory) into a
CSV, then prints a summary. The phase 1 plan asks for a 72-hour run;
that one runs on the G2 sandbox.

## Simulated switches (phase 3, B7)

500 switches with 50 ports each, which answer SNMP on addresses of their own
in `127.0.0.0/8`, with counters that grow. On the machine of the server:

```
ulimit -n 8192                                 # one socket per switch
$L devices --devices 500 --ports 50 --dead 50 &   # the last 50 say nothing
$L seed-devices --url http://127.0.0.1:3000 --token sntl_... --devices 500
$L report ...
$L cleanup --url http://127.0.0.1:3000 --token sntl_...
```

First add the credential by hand, since a token may not: Configure >
Credentials, name `lt-devices`, SNMP v2c, community `lt-public`, used
everywhere. `seed-devices` makes a folder `lt-devices` with that credential and
the port, and hosts `lt-sw-0000` and on with their "SNMP answers". Whoever adds
something to read from a device adds it there, and to `sentinel_simdevice::made`
when the switches lack it.

2026-12-24, 4 vCPU, everything on one machine, 500 switches of which 50 are
dead, only "SNMP answers": poll lag p99 18 ms at worst, server CPU 4 % of a
core at most, 39 MB of memory. Dead switches do not hold up the others.

With port checks (D5), 2026-12-25, same machine: 500 switches of 50 ports, 50
dead, each live one hearing the core on two uplinks, so 900 ports got a check by
themselves. Polls come every minute, all ports every five. Poll lag p99 39 ms at
worst, server CPU 5 % of a core median and 19 % peak, 292 MB of memory, 22,500 ports
and 230,000 values kept.

With everything of phase 3 (J1), 2026-12-25, same machine and switches, 90 minutes,
sampled every 10 seconds; some of the time the machine also compiled:

| Measure | Result |
| --- | --- |
| Poll lag | p99 250 ms at worst, longest 0.9 s (allowed: 10 s) |
| Server CPU | 5 % of a core median, 20 % peak |
| Server memory | 332 MB, level from the 7th minute to the end |
| Queue, refused, write errors | 0 |
| Dead site of 50 switches | no effect on the others; one problem each, the checks behind it are symptoms |
| Kept | 100,350 graphs, 231,750 current values, 47 million points a day |

Found by it and fixed:

- **The cause of each problem was looked for slowly.** With 200 problems open it took a
  second, every 15 seconds, and new results of those hosts waited for it. It grew with
  the number of problems and of checks. 250 problems on 500 hosts: 2.5 s before, 0.12 s
  after (migration 0121).
- **Graphs of ports would have needed too much disk.** A division fills all 52 bits
  behind the point, and noise does not compress: 26 bytes for each 5 minutes, 130 GB a
  year. Rates are now kept to 1 part in 130,000 (`traffic::short`): 11 bytes.
- **5-minute averages lay uncompressed for up to 17 days**, 3.5 GB a day. Now 2 to 4
  days (migration 0122).

Disk at that size with the default retention, worked out from the measured bytes
per point: single readings 17 GB, 5-minute averages 70 GB, hourly ones 45 GB after 5
years. That is about 130 GB, in line with
[Data retention](../../help/data-retention.md).

Still open: the 72 hours. They need a machine that is on that long, with `report
--minutes 4320` as above.

## Results

Sandbox, 2026-12-23: 4 vCPU container, release build, server and
TimescaleDB 2.30 (PostgreSQL 16) on the same machine, 20-minute run at
full size after seeding:

| Measure | Result |
| --- | --- |
| Seeding 300 hosts and 20,000 services through the API | 158 s (after the fix below) |
| Checks per second | 322 median (20,000 services plus 300 host checks every 60 s) |
| Poll lag | p50 0 ms, p95 1 ms (worst 3 ms), p99 51 ms median (worst 96 ms) |
| Results per minute | 19,500; none refused, no write errors |
| Result queue | peak 8,929 of 10,000 right after seeding (first runs of 20,000 checks at once), then 0 to 150 |
| Server CPU | 35 % of one core median, 51 % peak |
| Server memory | 406 MB at start of the run, 489 MB peak, still rising slowly at the end: the 72-hour run must show it levels off |
| Push pings | 3,000 sent, 0 failed |
| Scheduler reload | about 100 ms for 20,000 checks, every 5 s |
| Problems opened | none (all targets answered) |
| Database growth | about 8.4 GB a day uncompressed; TimescaleDB compression measured 107 MB to 18 MB (about 6x) |

Disk sizing at full size, with the default retention (raw 30 days,
compressed after 2): about 2 x 8.4 GB raw plus 28 days x 1.4 GB
compressed, so 55 to 60 GB for metrics, plus the rollups. Recommend
100 GB of disk for 20,000 services; the 20 GB in the homelab trial
requirements is plenty for a few hundred.

## Found and fixed

- **Adding services stalled at about 12,000.** Every service added
  through the API asked the scheduler for a full reload and waited for
  it; reloads ran back to back, each slower than the last, keeping the
  runner and every check waiting. The runner now answers all waiting
  reload requests with one reload ([scheduler.md](scheduler.md)). Before:
  12,900 services after 15 minutes and slowing; after: 20,000 in 158 s.
- `SchedulerStats` now reports p99 poll lag, reload count and the last
  reload's duration; System health gives `poll_lag` and `intake`.

## Still to watch

- Memory growth over 72 hours.
- The first minute after adding thousands of checks fills the result
  queue to about 90 %. First runs are spread over a minute at most
  ([scheduler.md](scheduler.md)); a longer spread would leave new checks
  PENDING for longer.
