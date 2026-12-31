# One outage, one alert (developer notes, phase 2 C3 and C4)

Code: `migrations/0033_host_parents.sql`,
`crates/sentinel-store/src/{telling,host_parents,service_dependencies}.rs`,
`crates/sentinel-server/src/{parents,dependencies}.rs`. Tests:
`crates/sentinel-server/tests/telling.rs`. User-facing:
`v2/help/one-outage-one-alert.md`.

## In the web app

`host/RelativesCard.tsx`, `service/DependenciesCard.tsx` and
`problems/Symptoms.tsx`. `list/Picker.tsx` picks several hosts or services by
typing.

## Parents

`host_parents` holds the hosts a host is reached through, set by hand
(`GET/PUT /hosts/{id}/relatives`, from either side). Changing them needs
`inventory.edit` on each host whose **parents** change. Loops are refused
under an advisory lock.

The dialog asks `GET /hosts/{id}/relatives/choices` what to leave out: hosts
that would make a loop, and (under "Behind it") hosts that have a parent
already, unless the person wants to see those.

Only parents that say something count: enabled, with a check of their own,
and a result (`host_parent_states`). A host is **cut off** when all of those
are DOWN or UNREACHABLE (`host_cut_off`); a host without any never is.

`parents::judged` turns a host check's DOWN into UNREACHABLE when the host is
cut off. UNREACHABLE opens no problem and leaves an open one as it is.

A host is also cut off while every link of its site is down
([redundancy.md](redundancy.md#a-site-that-is-cut-off)).

While a host runs at another site, the switch it is seen on there is its only parent, and the
links of that site count instead (`parents_now`, `runs_within`;
[where-a-host-runs.md](where-a-host-runs.md#away-and-cut-off)).

## Service dependencies and alerts off

`service_dependencies` (`GET/PUT /services/{id}/dependencies`): while a
service another one depends on is CRITICAL, on any host, problems of the
other are its symptoms (#73). Any one of them is enough. Loops are refused.
Clone host does not copy them. Checks read from a device depend on its "SNMP
answers" by themselves (view `service_links`, [devices.md](devices.md)), and VPN tunnels on
the internet line below them ([vpn-tunnels.md](vpn-tunnels.md#the-line-below)).

`hosts.alerts` (`PUT /hosts/{id}/alerts`): off means checked, counted and
usable as a parent, but `problems_held` leaves the host out, so nobody is
told. Problems that are open when it is turned on are told then. Alerts must
check it before repeating or escalating as well (D5).

## Causes and symptoms

`root_problem(host)` is the open problem that explains why a host cannot be
reached: its own host problem, or else the one of the nearest host above
that is not cut off itself. `problems.root_id` points at it, for problems of
its services and triggers and for a host problem that opened before its
parent went down. `cause_of` adds service dependencies to it. The timeline gets `symptom` and `cause_over`.

## Who is told, and when: `telling::settle`

**The only place that sets `announced`.** The engine is always asked with
`suppressed`, and triggers open problems the same way, so every problem
starts `held`. `settle_checks` runs in the same transaction (for that check) and
`settle` every 15 s (for all). It lets go of a held problem unless

- its host or service is in downtime, or it flaps;
- alerts are off for the host;
- it has a cause (`root_id`);
- it **waits** (view `problems_held`): what it depends on was not checked
  since the problem began, or is failing itself. A service depends on its
  host and the services it was given; a host on its parents, where one that is known to be up is enough.
  Services of a host without a check of its own (an outside service) depend on its parents
  directly (migration 0260).

Waiting is what makes the order of checks not matter: a server found down
before its switch says nothing until the switch was asked. `telling::waiting`
names the hosts to ask and the scheduler checks them at once, so this takes
seconds. After `WAIT_AT_MOST` (5 minutes) people are told anyway: rather a
needless alert than none.

When a cause is over (`root_over_at`), its symptoms count again only after a
newer check of their own, for the same reason.

**It must cost next to nothing**, because it runs after every single result.
Two things made it too slow for 20,000 checks a minute (P4-J4):

- After a result, `settle_checks` looks only at the problems of that check and
  of the host's services that depend on it, or at all of the host after its host
  check. A server with 67 failing checks had all 67 looked at for each of its
  results. The rest follows within 15 s, with the `settle` for all. A host
  without open problems is done after one quick question.
- PostgreSQL takes about 7 ms to plan the statement on `problems_held` and under
  1 ms to run it. It is only asked when something is held, and uses one plan per
  connection (`plan_cache_mode`, for that statement only).

What `settle` returns is due to be sent (D1). A problem that was announced
and then became a symptom, or is in downtime, must not be repeated or
escalated (D5): check `root_id`, `downtime_at` and `hosts.alerts`.
