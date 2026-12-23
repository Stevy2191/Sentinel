# Trigger expressions

Most checks only need **thresholds** ("warning at 80 %, critical at 90 %").
A **trigger expression** is for what a threshold cannot say: a value over
time, a trend, or several metrics together. For example:

```
avg(cpu_util, 15m) > 90 and last(load5) > 8
```

fires when the processor has averaged over 90 % for 15 minutes **and** the
load is above 8 right now. Sentinel checks your expression as you type and
points at the exact spot of a mistake. To save one on a host so it opens
and closes problems, see [Triggers](triggers.md).

## Metrics

Use the metric's name as Sentinel shows it on the service's graph, such as
`cpu_util` or `rtt_avg`.

| Write | For |
| --- | --- |
| `cpu_util` | A metric of this host |
| `if_in_bps[Gi1/0/1]` | One of several: an interface, a disk |
| `disk_used_pct["C:\\"]` | An instance with unusual characters, in quotes (`\"` for a quote, `\\` for a backslash) |
| `/core-sw-01/cpu_util` | A metric of another host, by its name |

## Functions

Windows are a time (`30s`, `15m`, `2h`, `7d`, `1w`; up to 31 days) or a
number of samples (`#5`).

| Function | Gives | Example |
| --- | --- | --- |
| `last(m)` | The latest value; `last(m, #2)` the one before | `last(load5) > 8` |
| `avg(m, window)` | The average | `avg(cpu_util, 15m) > 90` |
| `min(m, window)` | The lowest | `min(ups_runtime, 10m) < 5` |
| `max(m, window)` | The highest | `max(rtt_avg, 5m) > 200` |
| `sum(m, window)` | The total | `sum(errors, 1h) > 100` |
| `count(m, window)` | How many samples; `count(m, window, > 90)` how many are above 90 | `count(rtt_avg, 10m, > 100) >= 3` |
| `change(m)` | Latest value minus the one before | `change(uptime) < 0` (it restarted) |
| `diff(m)` | 1 when the latest value differs from the one before | `diff(serial_number) = 1` |
| `nodata(m, window)` | 1 when nothing came in the window | `nodata(backup_size, 26h) = 1` |
| `percentile(m, window, p)` | The p-th percentile (0 to 100) | `percentile(rtt_avg, 1h, 95) > 150` |
| `trendline(m, window, ahead)` | Where a straight line through the window will be `ahead` from now | `trendline(disk_used_pct, 1d, 7d) > 100` (full within a week) |

Combine them with `+ - * /`, compare with `> >= < <= = <>`, and join with
`and`, `or`, `not` and parentheses. `and` is checked before `or`, so
`a or b and c` means `a or (b and c)`: add parentheses when in doubt.

## When there is no data

A function with nothing to work on (no samples in the window yet, or a
metric name that does not exist) is **unknown**, and so is the comparison
built on it. Sentinel does not guess: an unknown trigger neither fires nor
clears, and the service shows why. Where the answer does not depend on it,
the rest decides: `unknown and false` is false, `unknown or true` is true.
`count` and `nodata` are never unknown: no samples means 0 and 1.

## Tips

- Prefer a window to `last` for noisy values: `avg(cpu_util, 5m) > 90`
  ignores a single spike, `last(cpu_util) > 90` does not.
- Set a **recovery expression** to close only once things are clearly
  better, for example open at `avg(cpu_util, 15m) > 90` and close at
  `avg(cpu_util, 15m) < 80`, so a value hovering at 90 does not open and
  close over and over.
- Use the **expression tester** to see when your trigger would have fired
  over the last 7 days before you save it.
