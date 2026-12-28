# Retired hosts (developer notes, P3-I2)

Code: `crate::retired`, `sentinel_store::retired`, `src/api/retired.rs`,
migration 0083. Tests: `tests/retired.rs`. Page:
`web/src/pages/RetiredHosts.tsx`, tested in `web/e2e/retired.last.spec.ts`.
User-facing: `v2/help/retired-hosts.md`.

- There is no job and no stored list. `store::list` works it out from
  `check_status` each time: hard DOWN, `last_change` at least
  `hosts.retired_after_days` ago without the planned downtime in between.
- UNREACHABLE is not DOWN, and `host_cut_off` leaves out a host behind
  something that is down. A host that was not checked for two days is left out
  too: Sentinel itself may have been off.
- `hosts.kept_at` is when someone chose to keep it. It counts while the outage
  began before it, so nothing has to be cleared when the host comes back.
- `keep` and `remove` lock the hosts and look at the list again. If one is no
  longer on it, the whole request is refused (409).

| Request | What |
| --- | --- |
| `GET /hosts/retired` | `{days, items}`, the longest down first; only hosts the caller may edit |
| `POST /hosts/retired/keep`, `/remove` | `{"host_ids": [7, 9]}`, 1 to 500, all or none |
