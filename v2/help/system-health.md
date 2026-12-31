# System health

**Admin > System health** shows how Sentinel itself is doing. You need the
**Manage settings** permission to open it.

## What it shows

- **The version**, under the title, with the build and its day, and how long Sentinel has
  been up. After an [update](install-with-docker-compose.md#updates) both are new.
- **CPU, memory and disk** of the machine Sentinel runs on, with the last
  24 hours. In a container this is the whole machine (or VM), not only
  Sentinel's share. Memory used for caching counts as free. Disk is the
  fullest of the disks that hold Sentinel and its secrets folder; with the
  Compose file, the database is on the same one. A database on another
  machine needs its own check.
- **Checks per second** (per minute when there are few) and **results per minute** over the last minute,
  and how many hosts and services are switched on.
- **Checks start late by:** 95 of 100 checks start with less delay than
  this. Under 10 seconds is fine.
- **Parts:** each part of Sentinel with a state and one line of
  detail.

  | Part | What "Slow" means |
  | --- | --- |
  | Scheduler | Checks start more than 10 seconds late (95th percentile). "Off" when the server was started with `SENTINEL_CHECKS=off` |
  | Result intake | The queue of results waiting to be saved is over 80 % full, or results were refused |
  | Trigger evaluator | Triggers have not been evaluated for 90 seconds |
  | Database | Less than 90 % of reads come from memory: give PostgreSQL more memory (`shared_buffers`). "Down" when Sentinel cannot read it |
  | Backup | "Failing" when the last [backup](backups.md) failed or does not restore, "Late" when there was none for two days, "Off" when the nightly ones are turned off |
  | Active Directory | Only there when it could not be asked: "Failing", with the reason and for how long. See [Active Directory](active-directory.md#keeping-up) |

- **Heartbeat:** the call to an address outside that shows that this server
  is well. "Not arriving" when that address does not answer, "Held back"
  when Sentinel keeps quiet because one of its own parts stands still. See
  [Who watches Sentinel?](who-watches-sentinel.md).

- **Storage:** the database size, how much of it is metrics, how fast it
  grew over the last day, and the share of reads served from memory.

- **Sentinel is plugged into:** the switch, or the host, that Sentinel's own server hangs
  on. See [Parents found for you](parents-found-for-you.md). People who are limited to some
  sites do not see it.

## Sentinel monitors itself

Sentinel adds a host named **sentinel** the first time it runs, marked
**This Sentinel server** in the [Hosts](lists-and-live-updates.md) list.
Every minute it checks itself:

- The host is **Up** while Sentinel runs.
- Each part in the table above is a service on it: **OK**, **Warning** when it
  is slow or failing, **Critical** when it is down or late. The service says why. Like any other
  service, it opens a problem when it stays that way for a few checks.
- A part that has not been judged for three minutes turns **Unknown**.

You can rename, pause or remove these services. You cannot add them to
another host.

It also records its own numbers on that host as metrics:

| Metric | Meaning |
| --- | --- |
| `checks_per_second` | Checks started per second |
| `poll_lag_p95_ms` | How late checks start, 95th percentile, in milliseconds |
| `results_per_minute` | Check results taken in per minute |
| `ingest_queue_pct` | How full the result queue is |
| `db_size_bytes` | Database size |
| `db_cache_hit_pct` | Share of database reads served from memory |
| `cpu_pct` | Processor use of the machine |
| `load_1m` | Load average over one minute |
| `memory_pct` | Memory in use, without the cache |
| `disk_used_pct` | How full the disk is |
| `disk_free_bytes` | Free disk space |

The host also comes with these [triggers](triggers.md) on longer averages,
with limits you can change:

| Trigger | Opens when | Closes when | Severity |
| --- | --- | --- | --- |
| Checks running late | Poll lag averages over 30 s for 5 minutes | It averages under 10 s | High |
| Result queue filling up | The queue averages over 80 % for 5 minutes | It averages under 50 % | High |
| Database short of memory | Cache hit averages under 90 % for an hour | It averages over 95 % | Warning |
| Server disk filling up | The disk is over 80 % full for 5 minutes | It is under 78 % | Warning |
| Server disk almost full | The disk is over 90 % full for 5 minutes | It is under 88 % | High |
| Server disk full within a week | At the pace of the last 3 days, the disk is full in 7 days (needs 2 days of history) | At that pace it stays under 95 % | High |
| Server memory almost full | Memory averages over 90 % for 10 minutes | It averages under 85 % | Warning |
| Server CPU busy | CPU averages over 90 % for 10 minutes | It averages under 80 % | Warning |

You can change, turn off or remove these triggers, and add your own, for
example `trendline(db_size_bytes, 1d, 30d) > 400000000000` for a database
on course to pass 400 GB within a month. If you remove the **sentinel** host, Sentinel does
not add it again.

## Watch it from outside too

If Sentinel itself is down, nothing inside it can tell you: the host keeps
the last state it had. Let something else ask one of these addresses every
minute, such as another monitoring system or an uptime service. No sign-in
is needed.

| Address | Answers |
| --- | --- |
| `/health` | `{"state":"ok"}` while Sentinel runs |
| `/api/v2/health` | `"state":"ok"`, or `"degraded"` when Sentinel cannot reach its database. Look for the word `ok` in the answer |

Docker asks `/health` by itself every 30 seconds: `docker compose ps` shows
**healthy** or **unhealthy**.
