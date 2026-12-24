# Reading devices (developer notes, P3-B3)

A switch with 52 ports is asked once and not 52 times. One poll of a device
hands back the results of all its checks and everything it measured. Code:
`crate::devices`, `crate::scheduler` (`Collector`), `crate::ingest`
(`submit_all`), migration 0066. Tests: `tests/devices.rs`. How the device is
asked: [snmp.md](snmp.md). What it may be asked with:
[credentials.md](credentials.md).

## From checks to a poll

- Checks read from a device are services of the kind `snmp`. `params.part`
  says what of the device they are about.
- `specs` makes **one** entry for a host with such checks:
  `CheckId::Device(host)`. Its `DeviceSpec` has the port, the credentials the
  host may get (`Places::usable`) and the checks. Interval, retries, "Check
  now", missed polls and poll lag work as for any check.
- It runs in a pool of its own (`scheduler.concurrency_snmp`), so dead devices
  cannot hold up pings.
- A `Collector` answers with `Collected`: whether the device answered, and
  results that each name their host. The agent and the hypervisors (phase 5)
  use the same path.

## "SNMP answers"

The check with `{"part": "answers"}`, at most one per host, is whether the
device can be read. The others of the host depend on it without anyone saying
so: the view `service_links` has these next to the dependencies people set, and
`cause_of`, `problems_held` and the check for loops read it. When a device goes
quiet, "SNMP answers" is CRITICAL, the others are UNKNOWN, and there is one
problem with the others as its symptoms. It comes first in the results, because
those of one host are judged in order in one transaction.

An answer that is an error is an answer: "SNMP answers" stays OK.

## Which credential

The one a device accepted last comes first and is kept in `snmp_devices`, so a
restart does not send a wrong community again. When it fails, only it is tried
at the next polls, once, without a retry: **a dead device costs one wait of 2
seconds per interval**, whatever the number of credentials. The second failed
poll, and every tenth after it, tries all of them, since the community may have
been changed.

`last_worked` and `last_failed` of a credential are written once a minute at
most, as hundreds of devices share one.

## Adding something to read

Give it a `part`, let `check_params` accept its settings, read it in
`Shared::poll` after `open`, and judge it in `judge`. A poll has one deadline
(at most 30 s), so order what is read by how much it matters.

## Not here yet

- Storing what is measured of the device itself (`@device`): B4. Service names
  that start with `@` are refused already.
- `snmp` checks can be made with the API only. The pages come with H2 and H3.
