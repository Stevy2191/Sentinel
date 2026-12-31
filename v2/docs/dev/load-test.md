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
$L report --url http://127.0.0.1:3000 --token sntl_... --minutes 60 --pid $(pgrep -f sentinel-server)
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
CSV, then prints a summary.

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

## Agents (phase 5, B7)

300 made-up agents that enroll with keys of their own, report every 30 seconds,
keep a request waiting, and bring kept reports from the last hours, one a
minute. They speak as the real agent does but measure nothing.

```
$L agents --url http://127.0.0.1:3000 --install-token token.txt --agents 300 --hours 24 --minutes 60
$L cleanup --url http://127.0.0.1:3000 --token sntl_...
```

`token.txt` holds an install token for at least that many servers (`POST
/api/v2/agents/tokens` with `max_uses`). Every 30 seconds it prints how many
reports got through, how long the answers took, what is left, and what was
refused or lost. It fails when an agent was not let in, so run `cleanup`
before a second run: a host that has an agent makes a new one wait. From one
address at most 20 messages a minute may be turned away before the server stops
listening to it; those that are let in do not count.

All 300 returning after 24 hours, 2026-12-26, 4 vCPU, everything on one machine:

| | |
| --- | --- |
| Letting 300 agents in | 30 s (that is how the tool spreads them); all of them |
| Kept reports | 432,000, all in the database after 25 minutes; none lost or refused |
| Live reports meanwhile | every 30 s, answered in 5 ms (median), 69 ms at worst for 99 of 100 |
| Result queue | empty at every look: the pace stayed at 30 reports every 30 s for each agent |
| Server CPU | 5 % of one core median |
| Server memory | 44 MB before, 78 MB at the end |
| Database | 2.2 million points, 340 MB before compression |
| Problems from old data | none |

The same again on 2026-12-27 with every value of D1, judged by the checks of D2: the
432,000 kept reports were in after 25 minutes again, none lost. Live reports were
answered in 6 ms (median), 191 ms at worst for 99 of 100. The server used 7 % of one
core (median) meanwhile, 3 % afterward, and 88 MB of memory at most.

An agent that was stopped meanwhile was noticed after 2 min 25 s: three missing
reports, and the sweep looks once a minute.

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

## A whole network (phase 4, J4)

The switches can also make up one network: 10 sites with a head switch each,
the first switch of all as the core with the ARP table, LLDP between them, and
end devices spread over the access ports, some of which move now and then.
Every fourth is a phone that LLDP names. Each switch has a Cisco configuration to
copy over SSH, and one in ten changes between two copies.
`sentinel_simdevice::Campus` holds it, for tests too.

A scan needs addresses that answer, so this runs in two network namespaces
without a way out: the server in `lt-app`, the switches in `lt-net`. Nothing in
them reaches a real network. In `10.20.0.0/16`, 4,096 addresses answer a ping,
half of them behind a firewall that drops all else.

```
sudo ./scripts/load-test-net.sh up             # "down" removes it again
IN="sudo ip netns exec lt-net"; APP="sudo ip netns exec lt-app"
C="--devices 500 --sites 10 --stations 20000 --ssh-port 22"
$IN $L devices --bind 10.20.240.1 --port 161 --ports 50 --dead 50 --moves 20 $C &
$IN $L targets --bind 10.99.0.2 &              # for "seed --address 10.99.0.2"
$APP target/release/sentinel-server &          # its database over a Unix socket
$APP $L seed-devices --url http://127.0.0.1:3000 --token sntl_... --address 10.20.240.1 --port 161 $C
```

Add two credentials by hand first, both used everywhere: `lt-devices` as above, and
`lt-ssh`, kind SSH, user `sentinel`, password `example-password`. Then scan
`10.20.0.0/16` in Discovery, and copy with Tools > Config backup, **Back up all
now**, or wait for the night.

2026-12-26, 4 vCPU, everything on one machine, 500 switches (50 dead), 25,000
ports, 20,000 end devices, a scan of the /16 at 200 packets a second with
certificates, and the config backup, all at the same time (the second column: 10 minutes):

| Measure | Devices, scan and backup | With phase 1's 20,000 services on top |
| --- | --- | --- |
| Checks per second | 9 | 338 |
| Poll lag p99 (allowed: 10 s) | 32 ms at worst | 92 ms median, 286 ms at worst |
| Longest poll lag | 107 ms | 342 ms |
| Server CPU | 4 to 24 % of a core | 35 % of a core median, 64 % peak |
| Server memory | 350 MB, 600 MB after opening the largest pages | 600 MB, level for the 10 minutes after the pages were opened |
| Refused results, write errors | 0 | 0 |

- **MAC and ARP tables**: the first round, 943,000 MAC entries and 20,500 ARP
  entries, was read and stored in 90 seconds.
- **The scan** found all devices: 4,096 addresses that answer in 10 to 18 minutes,
  the 61,000 silent ones at 40 a second, which makes about 45 minutes in all (worked out, not waited for).
- **The nightly backup** of 450 switches took under 2 minutes. The 50 dead ones
  failed, as they should.
- **Pages** under that load: most under 0.35 s, Overview up to 0.9 s, Find 0.3 to 0.7 s, Address use 0.9 s,
  the map of the whole organization 0.6 s.

Found by it and fixed:

- **After every single result Sentinel worked out again who should be told.** With
  20,000 services results were judged at 115 a second where 340 came in: the queue
  filled up, checks ran up to 2 minutes late. Now it looks only at what the result can
  change, and PostgreSQL no longer plans that statement each time
  ([one-outage-one-alert.md](one-outage-one-alert.md)).
- **Being late made it later.** Sentinel took checks whose results still waited
  for checks without data and opened a problem for each, 12,000 in all. It
  no longer looks for quiet checks while results wait ([ingest.md](ingest.md)). From
  that state it caught up in 90 seconds.
- **Matching neighbors with hosts** took 170 ms a switch, now 3 ms.
- **Scans were slow where many devices answer**: 256 of them took 49 s, and 149 s
  behind a firewall. Sentinel now looks closer at 64 at a time instead of 16: 20 s
  and 61 s.

Known and left as it is:

- The Connected page of the core switch takes 2.8 s: all 20,000 devices are behind its
  ports, and it reads every MAC table of the network to tell on which switch each is.
  An access switch takes 0.6 s.
- A computer behind a firewall holds a scan up for the time its ports take to
  not answer.

## Still to do: the three-day watch

**Not done yet.** The plans asked for a separate 72-hour run at full size. The owner
dropped it on 2026-12-30: the shorter runs on this page already show that checks stay on time.
What they cannot show is whether memory or the database slowly grows over days,
so that is watched on the first production rollout. It holds up no phase.

1. Add the devices in batches. Start once most of them are in.
2. Leave Sentinel without an update or a restart for three days: a restart
   empties its memory, and the count starts again.
3. At the start and at the end, note the memory of Sentinel's own container
   (`docker stats --no-stream`). The host **sentinel** keeps the rest by itself
   ([System health](../../help/system-health.md#sentinel-monitors-itself)):
   `memory_pct`, `db_size_bytes`, `disk_free_bytes` and `poll_lag_p95_ms`.
4. Compare the same hour of the first and the last day.

| What | Good | Look into it |
| --- | --- | --- |
| Memory | Levels off | Still rising on the third day |
| Database and disk | Grow evenly, and slower once compression starts after 2 days | Growth speeds up, or the disk would fill within the retention |
| Checks start late by | Under 10 seconds all the time | Later each day |

Write the result here, with sizes only: no names or addresses of the network it ran on.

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
| Server memory | 406 MB at start of the run, 489 MB peak, still rising slowly at the end: the three-day watch must show it levels off |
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

- Memory growth over days: see [the three-day watch](#still-to-do-the-three-day-watch).
- The first minute after adding thousands of checks fills the result
  queue to about 90 %. First runs are spread over a minute at most
  ([scheduler.md](scheduler.md)); a longer spread would leave new checks
  PENDING for longer.
