# Push checks (heartbeats)

A **push** service (kind `push`) is the other way round from every other
check: Sentinel does not go and look, your job tells Sentinel it ran. Use
it for backups, cron jobs, scheduled tasks, certificate renewals, or any
script that should run on a schedule. If the ping does not come, the
service turns **CRITICAL**, so a job that silently stopped running is
caught.

## Adding one

**Monitor > Hosts > Add host > Backup or scheduled job** adds a job on its own.
To keep it with the server it runs on, add a service to that host, pick
**Push**.

Set how often the job runs. When you save, Sentinel shows the service's
**push URL** once, such as:

```
https://sentinel.example.org/api/v2/push/sntp_3q8...Xk
```

Copy it now: Sentinel keeps only a fingerprint of it and cannot show it
again. If you lose it, or it leaks, use **New push URL** on the service:
the old URL stops working at once.

| Setting | Default | |
| --- | --- | --- |
| How often the job runs (`period_seconds`) | 3600 (1 hour) | 60 seconds to 31 days, such as 86400 for a nightly job |
| How late it may be (`grace_seconds`) | 300 (5 minutes) | 0 to 7 days. Give long jobs enough room |
| Unit of the value (`unit`) | none | Such as `GB` or `rows`, shown with the value |

## Sending a ping

Call the URL at the end of the job. No sign-in is needed: the URL is the
password, so treat it like one.

Linux or macOS (cron):

```
30 2 * * * /usr/local/bin/backup.sh && curl -fsS -m 10 --retry 3 "https://sentinel.example.org/api/v2/push/sntp_..." > /dev/null
```

Windows (PowerShell, Task Scheduler):

```
Invoke-RestMethod -Uri "https://sentinel.example.org/api/v2/push/sntp_..." -TimeoutSec 10
```

A ping can say more than "it ran". Add any of these to the URL (or send
them as a JSON body with `POST`):

| Field | What | Example |
| --- | --- | --- |
| `status` | `ok` (the default), `warning`, `critical` or `unknown`, or the job's exit code: 0 OK, 1 warning, 2 critical, 3 unknown, anything else critical | `?status=$?` |
| `msg` | A message, up to 1,000 characters | `&msg=Backup%20finished` |
| `value` | A number to graph, such as the backup's size | `&value=41.5` |

For example, to report the exit code and the size of a backup:

```
/usr/local/bin/backup.sh; rc=$?
curl -fsS -m 10 --retry 3 "https://sentinel.example.org/api/v2/push/sntp_...?status=$rc&value=$(du -sBG /backup | cut -f1 | tr -d G)"
```

```
curl -fsS -m 10 -H "Content-Type: application/json" \
  -d '{"status": "warning", "msg": "Backup finished with 3 skipped files", "value": 41.5}' \
  "https://sentinel.example.org/api/v2/push/sntp_..."
```

## What each result means

- **Pending**: no ping yet. A new push check waits for its first ping
  before it can be late.
- **OK**, **Warning**, **Critical**, **Unknown**: what the last ping said.
  A ping's state counts at once (there is no re-check to confirm it), and
  the next OK ping clears the problem.
- **Critical** "No ping for 1 h 10 min (expected every 1 h, 5 min grace)":
  the job is late by more than the period plus the grace time. Sentinel
  looks once a minute.

Pings to a paused or disabled service (or host) are answered but not
recorded.

## Good to know

- Each service takes at most 30 pings a minute; more are refused with
  "Too many requests".
- An address that sends many URLs that do not exist is blocked for a
  minute, so URLs cannot be guessed.
- The value is kept like any other measured value and can be graphed.
- Pings come in through the same address as the web interface. If
  Sentinel is behind a reverse proxy, the proxy must pass
  `/api/v2/push/` through, see [Reverse proxy](reverse-proxy.md).
- Sentinel's own log shows push URLs as `/api/v2/push/…`, without the
  token. A reverse proxy's access log has the whole URL, so keep those
  logs as private as the URLs themselves.
