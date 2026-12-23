# System health

**Admin > System health** shows how Sentinel itself is doing. You need the
**Manage settings** permission to open it.

## What it shows

- **Checks per second** and **results per minute** over the last minute,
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

- **Storage:** the database size, how much of it is metrics, how fast it
  grew over the last day, and the share of reads served from memory.

## Sentinel monitors itself

Sentinel adds a host named **sentinel** the first time it runs. Every
minute it records its own numbers there as metrics:

| Metric | Meaning |
| --- | --- |
| `checks_per_second` | Checks started per second |
| `poll_lag_p95_ms` | How late checks start, 95th percentile, in milliseconds |
| `results_per_minute` | Check results taken in per minute |
| `ingest_queue_pct` | How full the result queue is |
| `db_size_bytes` | Database size |
| `db_cache_hit_pct` | Share of database reads served from memory |

The host comes with three [triggers](triggers.md), so a struggling server
raises a problem like anything else:

| Trigger | Opens when | Closes when | Severity |
| --- | --- | --- | --- |
| Checks running late | Poll lag averages over 30 s for 5 minutes | It averages under 10 s | High |
| Result queue filling up | The queue averages over 80 % for 5 minutes | It averages under 50 % | High |
| Database short of memory | Cache hit averages under 90 % for an hour | It averages over 95 % | Warning |

You can change, turn off or remove these triggers, and add your own, for
example `trendline(db_size_bytes, 1d, 30d) > 400000000000` for a database
on course to pass 400 GB within a month. If you remove the **sentinel** host, Sentinel does
not add it again.

If Sentinel itself is down, nothing inside it can tell you. Watch it from
outside too, for example with a website check on its address from another
monitoring system or an uptime service.
