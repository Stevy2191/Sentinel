# How checks are scheduled

Every check (a host's up/down check and each of its services) runs on its
own timer. Three settings decide the timing. You can set them for
everything, a folder or site, a rule, or one host (see
[Thresholds and settings](thresholds-and-settings.md)):

| Setting | Default | What it does |
| --- | --- | --- |
| Check interval (`check.interval_seconds`) | 60 seconds | How often the check runs while things are fine (10 seconds to a day) |
| Retry interval (`check.retry_interval_seconds`) | 60 seconds | How soon it runs again after a failure, to confirm it |
| Attempts (`check.max_attempts`) | 3 | Failures in a row before it becomes a problem (1 to 10) |

For example, with a 30-second interval, a 10-second retry and 3 attempts, a
service that stops answering is a problem about 20 seconds after the first
failed check. A single blip that recovers on the retry never becomes one.

## What you can count on

- **New checks run right away.** A new check runs for the first time within
  about a minute, however long its interval is, and then settles into its
  normal rhythm. The second run can come sooner than a full interval.
- **Checks are spread out.** Checks with the same interval start at
  different moments across it, not all at once, even when you add many
  hosts together.
- **A restart does not start the wait over.** Each check continues from its
  last result. Checks that came due while the server was off run within
  about a minute, spread out too.
- **A slow check never holds up the others.** Each runs on its own. If a
  check is still running when it is due again, that run is skipped rather
  than piling up a second copy.
- **No catch-up storms.** If the server was busy or stopped, a check that
  missed several runs runs once, not once for each.
- **Changes apply within seconds.** A new host or service, a paused host,
  or a new interval reaches the scheduler within 5 seconds. A shorter
  interval counts from the last run, so it takes effect right away.
- **Check now** on a host runs its own check and all its services at once.
  It needs the **Work on problems** permission for that host.
- [Domain expiry](domain-expiry.md) checks run at most every 12 hours
  and retry at most hourly, whatever the intervals above say.
- A check gets at most its interval (and never more than 60 seconds) to
  finish. One that takes longer counts as failed, with "The check did not
  finish within N seconds."

Paused and disabled hosts are not checked. Agent hosts are never polled:
they become DOWN when they go quiet for 3 intervals, and any service that
has not reported for 3 of its intervals becomes UNKNOWN. That silence is
already the confirmation, so the problem opens at once, without the retry
attempts above. [Push checks](push-checks.md) report in by themselves and
become CRITICAL when their ping is later than its period plus grace.

## How many checks run at once

Each kind of check has its own limit, so a flood of slow websites cannot
stop pings from running:

| Setting | Default | Covers |
| --- | --- | --- |
| `scheduler.concurrency_icmp` | 64 | Ping |
| `scheduler.concurrency_tcp` | 128 | TCP ports |
| `scheduler.concurrency_http` | 128 | Websites and certificates |
| `scheduler.concurrency_dns` | 32 | DNS and domain expiry |
| `scheduler.concurrency_snmp` | 64 | Network devices read over SNMP |
| `scheduler.concurrency_latency` | 500 | [Latency](latency.md) targets: each takes one all the time |

Raise a limit if **System health** shows the poll lag growing (checks
starting later than they are due). Lower one if a firewall or a small DNS
server complains about too many connections. Changes apply within seconds.
