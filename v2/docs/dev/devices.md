# Reading devices (developer notes, P3-B3, B4, C2, D1 to D4, E1 and E2)

A switch with 52 ports is asked once and not 52 times. One poll of a device
hands back the results of all its checks and everything it measured. Code:
`crate::devices`, `crate::scheduler` (`Collector`), `crate::ingest`
(`submit_all`), migrations 0066 to 0070 and 0072. Tests: `tests/devices.rs`. How the device is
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

An answer that is an error is an answer: "SNMP answers" stays OK. One that says
that the sign-in may not read, or that has no data at all (`SnmpError::NoData`,
[snmp.md](snmp.md#errors)), is not: it is CRITICAL as with silence, so that the
others are its symptoms, the next credential is tried, and nothing that was known
of the device is taken for gone.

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

## At the size of D2

500 switches with 50 ports, 50 of them dead, everything read
([load-test.md](load-test.md#simulated-switches-phase-3-b7)): polls start 24 ms
late at most, 10 % of one core, 170 MB, 90,000 graphs.

## What is kept

| What | Where | Notes |
| --- | --- | --- |
| Every value, as it is now, with its range of about a day (All data) | `device_values` | Unlogged: a crash empties it and the next polls fill it |
| Those worth a graph | Series of the service `@device` | They outlive the checks that look at them |
| Ports | `interfaces`, `interface_numbers` | Ids never change |
| Hardware, serials, versions | `host_inventory`, `host_inventory_changes` | The first look at a device is no change |

- A `Reading` is a value of a poll. `Values::keep` writes only what changed,
  and every 10 minutes what did not, so a switch at rest costs almost nothing.
  The range is kept in memory in steps of 3 hours and goes on from the row
  after a restart. A value nobody read for a week is deleted.
- `graphs` makes one result of the readings marked with `graphed()`, with
  `Verdict::Values`: ingest stores it and judges nothing.
- **Rates, not counters**, are kept as graphs: averages of a counter mean
  nothing, and a restart would show as a spike.
- The instance of a port's values is its `interfaces.id`. A check points at
  them with `params.instance`, and with `params.metric` at one of them;
  `status::check_series` finds its graphs that way.

### Which port is which

`ports::sync` recognizes a port by its name (its long name when names repeat),
then by its MAC address when only one port has it. Never by its number: a
restart can give every port another one. Past numbers are kept with their
times (`interfaces::at_number`), because flows and traps say only the number.
A port is gone only when the device was read to the end without it, and keeps
its id if it comes back.

## Ports

`port_poll::Ports` is what is remembered of a device's ports between polls.

| What | When |
| --- | --- |
| All ports: names, state, speed, duplex, VLANs, traffic, errors, discards | Every 5 minutes, after a restart, and when a port is not where it was |
| Ports that matter, one by one: state, speed and all 12 counters | Every poll |

Ports that matter are those with a check (`{"part": "port", "instance": id}`),
bundles, and those with the role `uplink`, `network_link`, `wan` or
`server`. Before a port that is read by itself counts, its name is compared: a
stack can renumber its ports without a restart.

**All ports** get graphs of `port.in`, `port.out`, `port.errors` and
`port.discards`; **those that matter** of each direction and kind of packet too
(`traffic::COUNTED`). VLANs and tunnels are in All data, and get graphs only when
they matter. `port.in_used` and `port.out_used` (percent of the speed) are not
kept as graphs, since they follow from the others.

### From counters to rates

`traffic::Track` gives a rate only when it is sure (#41):

- The uptime says that the device started again: a gap. An uptime that went
  around after 497 days is told from that by the clock.
- A 64-bit counter that goes down began again. A 32-bit one went around only if
  it was near its top, alone, and the readings are less than 15 minutes apart.
- When one counter of a port began again, all of them did, even those that are
  further than before.
- More than the port can carry is a glitch, unless it happens three times in a
  row: then the speed is wrong, as with many tunnels. What VLANs and tunnels say
  of their speed is not used at all.
- Readings less than 20 seconds apart ("Check now") are skipped, since many
  devices renew their counters only every few seconds.
- 64-bit counters that stay at zero while the old ones move are for show.

### By month

`GET /hosts/{id}/ports/months?ports=` (`port_traffic::months`, D6) gives the 95th
percentile and the bytes of a port for this month and the 11 before it.

- It reads the 5-minute averages, which are kept for a year. Nothing is stored
  by month, so a changed time zone counts for the past too. One port with a year of
  readings takes about 0.4 s, 12 ports about 3 s; that is why 12 is the most.
- Months begin at midnight in the host's `time_zone`.
- A port that is read every 5 minutes misses a slot now and then. A gap of up to
  two slots goes on with the value before it, a longer one is a gap: `measured`
  tells how much of the month there is, and nothing is made up for the rest.
- Several ports are added up slot by slot first. The page leaves out ports of a
  bundle that is ticked too (`notTwice`); the API adds up what it is asked for.
- The series are looked up first and given as ids. A join would make the
  database read the pieces of every series there is.

Not built: groups of ports that are saved, or that span several devices.

### Pages

`web/src/devices/`: `DetectPanel` asks a device what it is and `OfferList` lets
people choose; Add host uses both, and `SnmpDialog` does the same for a host that
is there already. `DeviceTiles`, `BusiestPorts` and `InterfacesTab` are the parts
of the host's page; none shows what the device does not say. The page of a
port is `pages/PortDetail.tsx`; everything that shows a port links to it with
`portPath`. An offer and a check
are the same when part, metric and instance are (`offerKey`).

`POST /hosts` takes `credential_id`, the one that worked: the new host gets it as
its own setting unless its folder or a rule tries it already. Without that, a
host whose folder says nothing would try none.

The browser tests have no device: `network-device.changes.spec.ts` makes up what
detect answers, and `demo-states.sql` has a switch that was read (core-sw-02). To
try the real thing, start `sentinel-simdevice serve 127.0.0.2:1161 ...` and a
demo server with checks on, and set the folder's SNMP port to 1161.


`GET /api/v2/hosts/{id}/ports`, `/ports/{port}/graph?hours=` and `/values` (All
data).

## Neighbors

`devices::neighbors` reads LLDP (`lldpRemTable`) and Cisco's CDP at every full
look at the ports, and `store::neighbors` keeps one row for each neighbor, port
and protocol. The API makes one of a neighbor that speaks both.

- **Text from strangers.** Anyone who plugs something in can say anything here.
  It is cleaned, cut to length and only ever shown as text. It decides what a
  port is for and nothing else.
- **Which port of ours** LLDP means: by the name it gives that port, then as a
  bridge numbers it, then by `ifIndex`. Makers do not agree on this.
- **Which host of ours** it is (`host_of`): by its chassis id, which every device
  we read tells us of itself (`snmp_devices.chassis`), by the MAC address of a
  port, its name, its name without the domain, or its address. Only when exactly
  one host fits. A chassis id or MAC address alone is not enough when the neighbor names
  the MAC address of its port and nothing else fits, neither that, nor its name, nor its
  address (`another`): access points of one model can share the MAC address of a radio and
  call it their chassis. Such a neighbor is no host of ours.
  A host that says it is another chassis never does, and names from
  the factory ("UBNT") do not count. When a host is added or changed, and when its
  own ports are read, neighbors that no host fitted are looked at again
  (`recognize`), so "Add host" goes away at once.
- **Which port of that host** (`port_of`): by name, by what people wrote on it, by
  the printed number ("Port 5"), or by its MAC address when one port has it.
- **What it is** (`kind`): from what it says it does and from its description. A
  Linux server or NAS is known by the name of its system. UniFi OS says "Debian"
  whether it is a gateway or a recorder, so that alone says nothing, and UniFi
  switches do not pass on what a neighbor does. For `other` and `server`, the Role
  and type of our own host decide instead (`known_as`): that is how the port to a
  UniFi gateway becomes an uplink, with alerts.
- `gone_at` is set when a port is up and the neighbor is not there any more. While
  a port is down nothing is known of what is behind it, so the neighbor stays and
  only its `last_seen` gets older. After 90 days it is deleted.
- **Bundles** come from `dot3adAggPortAttachedAggID`, and from `ifStackTable` for
  those without a protocol. A port that is down leaves its bundle in these tables,
  but we keep it in: "1 of 2 up" is what people must see.

`GET /hosts/{id}/neighbors` has both. The name of a host is in it only for those
who may see that host; what the device itself said is there for everyone.

The Neighbors tab (`web/src/devices/NeighborsTab.tsx`), the Connected to column and
the port dialog read it. `addLink` fills in the Add host form from the address:
`?what=network&folder=&address=&name=`. Those ticked go to `AddSeveralDialog`
(`web/src/add/`), which takes any list of name, address and likely kind, so that
"Add several" and Discovery can use it too. It asks each with `POST /devices/detect`
and saves them with `POST /hosts`, three at once; those that fail stay with the reason.

## Port roles

`roles::decide` gives every port a role and a sentence that says why. In this order:

| Role | When |
| --- | --- |
| `wan` | The device passes traffic on and the default route goes out here, to the internet or on a gateway; or else a public address, or a name like `wan1`. Also every other line of a FortiGate's SD-WAN with a health check (`roles::lines`), as its routes may name one line only; not a tunnel in it. Never toward a switch or router of ours |
| `uplink` | A switch or router is there, and it leads up: the default route goes to it, or it is the only one around, or the only router. Not on a device that has a `wan` port: that is the top |
| `network_link` | Any other switch or router. Also a port on which three or more devices are heard over CDP: a switch is there that passes CDP on and says nothing of itself. When it is the only way there is, it is an `uplink`. The same when only the MAC table tells of a switch, see below |
| `access_point`, `phone`, `server` | What the neighbor says it is. A switch in the MAC table beats an access point and a phone, many stations only a phone |
| `unused` | A port with a connector, down for 7 days. `ifLastChange` tells that at the first look |
| `access` | Everything else |

- **A switch that says nothing** shows on a port that is up in the MAC table read last (`stations::behind`): a MAC address
  of a port of one of our switches or routers (by its Role) is there, or there are more than 8
  stations (`links::FEW`) and no server or access point of ours among them that could have them
  all. Once a link, a port stays one until 4 are left. That is why a phone adapter heard through a
  trunk does not make it a phone's port. A server without an SNMP host of its own and with more than
  8 virtual ones looks the same.
- A bundle and its ports share a role, a link before anything else. A port that is up while its bundle is down for an hour
  works alone, and is a port like any other.
- A next hop that begins with 0 is left out of the default route: a FortiGate says `0.0.0.1`
  where a provider or SD-WAN decides.
- A port that goes down keeps its role: that is when it matters most. Only access
  points, phones and servers become `unused` after 7 days.
- `PUT /hosts/{id}/ports/{port}/role` sets one by hand (`role_set`). It then never
  changes by itself, until `null` gives it back.
- When neighbors were read only in part, roles stay as they were.
- **Pages show a role only when a person set it** (`role_set`; the owner's choice,
  2026-12-25): Sentinel must not tell people what it guessed. The others decide how
  often a port is read and which ports get a check.

## Port checks

A port has **one** check (`{"part": "port", "instance": "<interfaces.id>"}`, D5): a
port in trouble is one problem, whatever is wrong with it. `port_check::judge` says:

| State | When |
| --- | --- |
| OK, "Shut down on the device" | `ifAdminStatus` is down: someone did that |
| CRITICAL | Down, or a part of it is missing |
| WARNING | Some ports of a bundle are down; 3 or more changes in 10 minutes; half duplex; slower than usual |
| By levels | `levels.port_used` (percent, the busier direction), `levels.port_errors` and `levels.port_discards` (per second), and over an hour `levels.port_damaged` (per second) and `levels.port_dropped` (percent) |

- **Changes** (`Flaps`) count what two polls see, and `ifLastChange` for what
  happened between them: the same state with another time is there and back. A
  device that gives the time now there tells nothing. After a restart of the device
  counting starts again.
- **Usual speed** (`interfaces.usual_speed_bps`): the highest it ever had. A lower
  one is the new normal after 7 days (`slow_since`). Physical ports only, as a
  bundle is slower for a reason that is told already.
- **After a start of Sentinel** the first poll has no rates. A check that was in
  trouble then gets no result at all until the second poll, so its problem neither
  closes nor opens again. The same when a poll cannot say: numbers that moved
  halfway, or a list of ports that was cut short.
- `DeviceCheck.levels` is by metric, and so are a port's own levels:
  `"levels": {"port_used": {"high": {"warning": 90}}}`.

**Losing a little all day** (`port_hour`). `Hour` keeps the last hour of each watched port in
pieces of five minutes; the value is what at least 7 of the 12 complete ones reached, so a burst or
a nightly backup of up to half an hour is 0. A piece that is not known counts as good.

- `port_damaged`: `ifInErrors` a second, WARN at 0.1. That is one bit in 10^10 on a full
  gigabit port, the most Ethernet allows. `ifOutErrors` is left out: some switches count
  drops there too.
- `port_dropped`: `ifOutDiscards` as a share of all packets out, WARN at 0.1 %. A share, as 100 a
  second is nothing at 10 Gbit/s and a lot at 100 Mbit/s. Under 0.1 a second is none. Pieces in
  which the port was as full as its level of `port_used` count as good. `ifInDiscards` is left
  out: many devices count there what was never meant for them.
- Catalyst 3650, 3850 and 9000 count **bytes** in `ifOutDiscards` before IOS XE 16.9.3
  (CSCuw50024); `counts_bytes` tells by `sysDescr`, and they are turned into packets by the average
  size. With `qos queue-stats-frame-count` on such a version the share comes out too low. The
  graphs show the counter as it is.
- **Someone's levels win.** Where `port_errors` or `port_discards` is set (check, host, rule or
  folder) and the one over an hour is not, that has no levels (`resolve::silenced_by`).
- After a start the hour of a check that was in trouble is read from the graphs, so its problem
  stays open.

**Which ports.** After each full read, ports whose role is in the setting
`ports.watch` (uplinks, network links and WAN unless a rule or folder says
otherwise) get a check by themselves, named "Interface" and the port's name, by the
system in the audit log. Not those shut down, nor a port of a bundle: the bundle
speaks for them. One that is down gets its check when it comes up, so that a cable that was
gone before the switch was added opens no problem. No check is ever taken away when a role changes. Deleting one sets
`interfaces.watch` to false, so it stays away; adding one by hand sets it to true.
A clone of a host gets no port checks, as ports are of one device.

**What they are called.** "Interface 0/26 (Kitchen camera)", with `ifAlias` in brackets
unless it only repeats the port (`full_port_name`). After each full read `name_ports`
renames the checks whose name is still the one Sentinel gave (`interfaces.check_name`,
or "Interface" and the port's name when that is NULL), as a person would: history,
problems and audit log go with it. Until the scheduler has the new name, `renamed`
translates. Rules and alert actions that name a check without the brackets still fit
(`bare_port_name`).

Rules in `thresholds.port` can have `port_roles`.

## Kinds of errors

`port_kinds::Kinds` reads them after the counters of all ports (every five minutes), for physical
ports whose `ifInErrors` or `ifOutErrors` is above 0, and keeps rates a second by port. No check
uses them. An error there never costs the ports their values.

| Value | From |
| --- | --- |
| `port.err_crc` | `dot3StatsAlignmentErrors` and `dot3StatsFCSErrors` |
| `port.err_symbol` | `dot3StatsSymbolErrors` |
| `port.err_long` | `dot3StatsFrameTooLongs` |
| `port.err_inside` | `dot3StatsInternalMacReceiveErrors` |
| `port.err_late` | `dot3StatsLateCollisions` and `dot3StatsExcessiveCollisions`: outgoing, so not part of `ifInErrors` |
| `port.err_short` | `locIfInRunts` (`1.3.6.1.4.1.9.2.2.1.1.10`), only asked of Cisco. It has the type of a plain number but only goes up |
| `port.err_other` | What is left of `ifInErrors`, never below 0 |

- A kind that is still 0 since the switch started gives no value, so that there are no graphs of nothing.
- Some switches leave a kind out of `ifInErrors` (a Catalyst 3850 did with symbol errors), or renew
  the total a little later. What the kinds are ahead is carried to the next reading, up to 1000.
- After a restart or a cleared counter that reading gives nothing.
- Seen on real switches: Catalyst 2960X, 3850, 4500-X and 9300, and an EdgeSwitch, have the table. The
  runts were compared with the total on a 2960X only.

The page (`PortErrors.tsx`) adds up the points of the last 24 hours. The usual causes are in
`error-kinds.ts` and the Help article; keep them the same.

## Optics and power over Ethernet

`port_extras::Extras` reads them each time all ports are read (every five
minutes) and gives values of the port: `port.light_in`, `port.light_out` (dBm),
`port.optic_temp` (°C), each with `_low` and `_high` when the optic names its
limits, `port.light_in_needs` when it does not (see below), `port.poe` (a word) and `port.poe_power` (W). An error there never costs
the ports their values. What a device can tell is looked for every 30 minutes and
when its ports change.

An EdgeSwitch can lack the standard table (`pethPsePortDetectionStatus`). Then the ports
come from `agentPethOutputPower` alone: one that gives power is `on`, and of the others only
"0 W" is known.

**A real EdgeSwitch gives no PoE over SNMP**, as far as known: models with 8 and 48 ports have no
standard table, and a 48-port one with firmware 1.12.2 has nothing below `4413.1.1.15` either, though
Ubiquiti ships the MIB (`EdgeSwitch-POWER-ETHERNET-MIB`). No SNMP view hid it. The reading stays for
other firmware and other makers.

Over SSH, `show poe status all` (privileged mode) gives detection, class, watts, volts and
milliamps by port, says Ubiquiti's command reference. To read it Sentinel needs: that command in
the fixed list of `sentinel-ssh`, an SSH sign-in for the switch with level 15, a parser tested on
output of real firmware, a poll of its own (a sign-in every five minutes shows in the switch's log,
so rather every 15), and the same command in the simulated device. Not built.

| Maker | Optics | Watts of a port |
| --- | --- | --- |
| Cisco | `CISCO-ENTITY-SENSOR-MIB`, limits of severity major and up from `entSensorThresholdTable`; else as below | `cpeExtPsePortPwrConsumption`; the port through `cpeExtPsePortEntPhyIndex` |
| HP, Aruba (ProCurve) | `hpicfXcvrInfoTable`, by ifIndex, with alarm limits | `hpicfPoePethPsePortActualPower` |
| Broadcom FASTPATH (EdgeSwitch) | `boxServicesFiberPortsOpticsTable`, no limits | `agentPethOutputPower` |
| All others | `ENTITY-SENSOR-MIB`: dBm, or watts named after a direction | none; `pethPsePortDetectionStatus` gives on, waiting or fault |

Which port a sensor belongs to: its name has the whole name of the port in it, or
it is inside a part that `entAliasMappingIdentifier` ties to the port. A sensor
that does not say "receive" or "transmit" is left out.

**No limit for received light.** A Catalyst 9300 gives none for some optics that the same model
has in another switch. Then the kind counts (`KINDS`): found in the model, description or name of the
part, with the least average light from Cisco's data sheets. It is kept as `port.light_in_needs`,
never as `_low`, so that pages and problems say that it is the kind's and not the device's. Two
kinds in one port, several lanes, or an unknown name: no limit. FASTPATH does not name the
kind.

**Better nothing than the wrong port.** FASTPATH does not say that its fiber
port numbers are those of `ifIndex`. They are used when every one is a physical
port; if they start at 1 and are fewer than the ports, only while no optic gets
light in a port that is down. PoE rows are used when no port number comes twice,
which leaves out stacks that count from 1 on each unit.

`PortNow::trouble` carries what is wrong to the check of the port: a WARNING
while it is up, more words behind "Down" otherwise. The API leaves these values
out when they are 30 minutes older than the rest, as for an optic that was taken
out. All of this comes from the makers' documents and was tested with made-up
devices only.

## Health

`health::Health` reads what the device's profile lists under `checks`: single
values in one request, then its tables, then the sensors of ENTITY-SENSOR-MIB.

- **What rarely changes is read every 30 minutes**, or as soon as the rows of a
  table are others: names, and which rows count. A table that was empty is not
  asked for in between.
- **The instance is the row's name** ("Temp 1"), with a number when names repeat,
  and never its index: a restart may change that. Clone host can copy such checks
  as they are.
- A sensor or part that the device says is not there gives no value, so an empty
  slot is not a problem. One that it says is broken is CRITICAL.
- Every number is kept as a graph, except voltages, currents and light levels of
  sensors (a chassis has hundreds) until a check looks at them.
- A device that goes quiet in the middle leaves what was read. The rest is
  UNKNOWN, with the reason.

A check of it has `{"part": "health", "metric": "cpu_pct", "instance": ""}`. It is
judged with the levels set for the check, or else those of the profile
([rules.md](rules.md#levels-levels)). How long a
value has been too high is remembered in memory only until then.

`POST /devices/detect` lists the same under `offers`, with the name and the
settings that a check for each needs. The first check that is read from a device
brings "SNMP answers" along, and that one cannot be deleted while others are there
(`Services::create_in`, `delete`).

## Offered and watched

What a device offers is in `device_offers`, by the metric and instance that a check
of it has in its settings.

The All data tab (`web/src/devices/AllDataTab.tsx`) joins it with `/values` by metric and
instance (`factsOf`).

- **Written down** at the first poll that read everything, and when three polls in
  a row offer the same other things. So a new profile in an update of Sentinel shows
  up at the first polls after it.
- **New** is what is worth watching (`recommend: watch`) and comes later than the
  rest. On a host that has been here for an hour, everything counts as later: nobody
  was asked. Just after adding a host, someone has chosen a moment ago.
- `POST /hosts/{id}/offers` watches, ignores (with a reason) and restores, all or
  nothing. `GET /devices/changes` lists the hosts with something to decide.
- `GET /hosts/{id}/offers/elsewhere` lists the other hosts that offer the same and that the caller
  may change; `POST /devices/offers` ignores or restores it on those, all or nothing.
- **Gone**: three polls in a row that read everything did not find what a check looks
  at, a part, sensor or port. `Verdict::Gone` closes its problems with a note (#40)
  and leaves the check PENDING with `check_status.gone_at`. Any result takes that away
  again, so a part that comes back is watched as before. Until the third poll there
  is no result.
- That something is gone is not silent: "SNMP answers" is a WARNING and names it,
  one problem for the device. It ends when the thing is back or its check deleted.
  Only a CRITICAL "SNMP answers" holds back other alerts.
- **A read that fails is not "gone".** A table that gave rows before and is refused
  now makes the poll incomplete, as silence does (`Health::refused`).

## Single values

`{"part": "value", "oid": …}` is a value a person chose (`devices/single.rs`).
All of a host are read in one request, after what every device is asked. `oid`
is always in numbers: the API turns a name into its number when it is saved
(`api/services.rs`), so a check keeps working when a MIB file is deleted. An OID
that names a column or leaves out the final `.0` is asked both ways. Numbers are
kept as the metric `value`; a counter's last reading is in memory, so after a
restart the first poll has no rate. Unlike other checks of a device, what it
watches can be changed. `SECRET` lists where devices keep communities: neither
these checks nor the SNMP tool read there.

## Restarts

`uptime::tell` compares the uptime with the one in `snmp_devices`, written every
10 minutes and at a restart. So a restart is noticed after polls that failed and
after Sentinel was off (#44), and an uptime that went around after 497 days is not
one.

- The device's own uptime (`hrSystemUptime`) counts where it makes sense, as
  `sysUpTime` begins again when only the SNMP agent does. When the source
  changes, nothing is compared.
- A check with `{"part": "restart"}` is a WARNING for 15 minutes, "It started
  again, after 41 days."
- After a restart the device is looked at again (it may run a new version), and
  all its ports are read.

## What a device is

`look::look` reads the system group, picks the profile
([device-profiles.md](device-profiles.md)) and finds vendor, model, OS, version
and serial number where the profile says. In ENTITY-MIB the device itself is
told from its parts: a power supply's model is never taken for the switch's.

- **After a poll**, at the first one, every 4 hours, and at once when the
  device's name, description or `sysObjectID` changed. `look::keep` writes the
  facts to `host_inventory` (item `device`, so each change has a date), the rest
  to `snmp_devices`, the labels `vendor:`, `model:` and `os:`, and the Role tag
  when the profile is sure and the host has none. Without that, the guess from
  the name stays in "Needs a look". The kind of a host is never changed.
- **What it consists of** (`parts.rs`): the same look reads chassis, modules, power
  supplies, fans and optics from ENTITY-MIB, each an item of `host_inventory` under
  its own name with part and serial number. Built-in parts without a number are left
  out. Of a stack or pair every chassis is listed, also the one that stands for the device.
  Supervisors, line cards and network modules are modules, though many are described by their
  ports ("10GE SFP+"). A part that is not in the table is gone, but only when the table was read to
  its end and the device is up for 15 minutes: modules start later than the switch.
  A change between two looks (4 hours) that is undone again is not seen.
  `GET /api/v2/hosts/{id}/inventory` lists parts and changes.
- **Before there is a host**: `POST /api/v2/devices/detect` with an address and
  a folder. It takes the permission to add hosts, since adding one sends the same
  credentials to the same place, and tries only what may be used in that folder.
  It suggests a name from reverse DNS, or else the device's own.
- `GET /api/v2/hosts/{id}/device` is all of it for the host's page.

**Type of host.** `GET /hosts/{id}/device` has `kind`, from `facts.kind` of the
profile (`null` for `generic`). When the host was added as another type, its page
offers to change it (`host/TypeOffer.tsx`); nothing is changed without a person.

## Not here yet

- The offers of a device have its health, not its ports: those are in `/ports`.
