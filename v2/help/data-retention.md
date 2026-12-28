# How long data is kept

Sentinel keeps every measurement as taken for a while, then keeps
averages for longer, so graphs stay fast and the database does not grow
forever.

| Data | Kept (default) | Setting |
| --- | --- | --- |
| Every measurement as taken | 30 days | `retention.metrics_raw_days` |
| 5-minute averages, lows and highs | 1 year | `retention.metrics_5m_days` |
| Hourly averages, lows and highs | 5 years | `retention.metrics_1h_days` |
| Daily averages, lows and highs | forever | |
| Messages in the delivery log, and events in the log of a [webhook](webhooks.md) | 90 days | `retention.delivery_log_days` |
| [Earlier versions](earlier-versions.md) of the configuration | 1 year, and always the newest 50 | Fixed |
| Old [configurations of devices](config-backup.md) | 2 years, and always the newest | `retention.device_configs_days` |
| State changes of hosts and services | 1 year | `retention.state_history_days` |
| [Backups](backups.md) | 14 days, 8 weeks and 12 months | `backup.keep_daily`, `backup.keep_weekly`, `backup.keep_monthly` |
| Problems | forever | |
| Audit log and change history | forever | |

Graphs pick the right detail for the time span: up to 6 hours shows every
measurement, up to a week 5-minute averages, up to 90 days hourly ones,
and longer spans daily ones. Highs and lows are kept with each average,
so a short spike still shows on a long graph.

Measurements older than 2 days are compressed, which saves about nine
tenths of the disk space.

## Changing how long

Set the values on the **Settings** page, or seed them with the
`SENTINEL_RETENTION_*` environment variables (see
[Configuration](configuration.md)). A change takes effect within an hour.
Shortening a period deletes the older data for good.

For about 500 network devices and 300 servers, plan for roughly 120 to
150 GB of database disk with the defaults (250 GB or more to be safe).
