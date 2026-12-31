# Device profiles (developer notes, P3-C1)

A profile says what a kind of device is, how its model and version are found,
and what of it can be watched, with which thresholds. It is a YAML file. Code:
`crates/sentinel-profiles` (no I/O). The files that ship are in its
`profiles/` folder and are listed in `library.rs`.

A file can only say **what is read**. It has no commands, no scripts and no
place for a secret, and fields that are not known are refused, so one from a
stranger can do nothing worse than read the wrong value.

## A file

```yaml
format: 1
id: example-switch            # never changes: hosts and checks refer to it
name: Example switch
extends: generic              # take over its facts and checks
match:                        # any of these; within one, everything must fit
  - object_id: 1.3.6.1.4.1.32473.1        # sysObjectID is this or below
  - object_id: 1.3.6.1.4.1.32473
    description: "System 2"               # sysDescr contains it, in any case
  - answers: 1.3.6.1.4.1.32473.1.1.0      # it has a value here
facts:                        # for each, the first source that gives something
  vendor: [{ text: Example }]
  version: [{ description: 'Version (\S+)' }, { chassis: version }]
  model: [{ value: 1.3.6.1.4.1.32473.1.9.0 }]
  serial: [{ first: 1.3.6.1.4.1.32473.1.8.1.2 }]   # the first row of a column
  kind: network               # network, ups or printer
  role: access                # the Role tag; leave it out when it is not sure
checks:                       # by an id that never changes
  cpu:
    name: CPU
    metric: cpu_pct
    unit: "%"
    recommend: watch          # watch (checked), graph (no check) or offer
    snmp:
      value: 1.3.6.1.4.1.32473.1.1.0
    thresholds:
      high: { warning: 80, critical: 95 }
      for_minutes: 5
  processor:                  # nothing after the colon: not on these devices
```

### `snmp`: how a value is read

| Field | Meaning |
| --- | --- |
| `value` | A single value (ends in `.0`), or a column: then there is one check for each row, and `name` must have `{label}` in it |
| `of` | The whole: the result is `value` as a percentage of it |
| `left` | `true`: `value` is what is left of `of`, and the result what is used. Without `of` it is what is left of 100 %, such as an idle processor |
| `free` | What is free: the result is `value / (value + free)` in percent |
| `number` | For a number in a text: a pattern with the number in its first group, `'60 Secs \(\s*([\d.]+)'` |
| `scale` | Multiplied with the value, such as `0.1` |
| `label` | A column with the name of each row, with the same index |
| `label_second` | A second column that is put behind the label, "Internet, wan1", when only both together tell the rows apart |
| `label_without` | A pattern that is cut out of each label, for devices that write the state behind the name: "Sensor 1, GREEN" |
| `label_index` | Instead of `label`, for a table without names: which number of the row's index it is called by, from 1. `2` is the group in `ifIndex.group` |
| `average` | `true`: all rows together make one check with their average, as for the cores of a processor |
| `worst` | `true`: all rows together make one check, with the state of the worst and the names of those that are not fine. For long lists, such as 40 sensors with an alarm each |
| `only` | Rows to keep: `{ oid, is: [...] }` or `{ oid, is_not: [...] }`, compared as text. A single value there goes for the whole table. `{ oid, rows: 2 }`: the whole table, when that column has two rows or more |
| `states`, `words` | For a number that is a word: `{ 1: ok, 3: critical, 5: skip }`, and what people call each |

A table with one row and no `label` needs no number: "Load {label}" is then
"Load".

`only` with single values also decides whether a single `value` is there at all.

Beside `snmp`, a check can say:

- `usual: true`: a word or text that should be what it usually is. What a check saw
  first is written into its settings (`usual`); anything else is a WARNING.
  `"wan1, wan2"` is fine as long as both are among what is there now.
- `lost: critical` (or `warning`): a row that is not listed any more is a problem of
  that check, as for a routing neighbor. Without it, it is something that was taken
  out ([devices.md](devices.md#offered-and-watched)).

`agent: true` is for servers with the Sentinel agent (`docs/dev/agent.md`): the metric
is one that the agent reports, in the unit it has there. Such a profile has
`match: [{ agent: linux }]` and is never picked for a device.

`built_in` is for what a file cannot describe: `answers`, `restart`, `ports`,
`default_route` and `sensors` (ENTITY-SENSOR-MIB), or `cisco_sensors` for Cisco's own
copy of it, and for printers `printer_state`, `printer_supplies` and `brother_supplies`. `fortinet_tunnels` reads the
[VPN tunnels](vpn-tunnels.md) of a FortiGate, and `cisco_ip_sla` and `cisco_qos` what a Cisco device
[measures itself and drops](ip-sla-and-qos.md).

## Starting from a LibreNMS definition

`cargo run -p sentinel-profiles --example from_librenms -- os_detection/x.yaml
os_discovery/x.yaml > x.yaml` writes a draft: the match, the sensors with a number of
their own (`num_oid`), scale, states and levels. What it cannot carry over stands in
the draft as a `TO DO`, mostly the column with each row's name: LibreNMS has it by its
name in the MIB. Everything is `recommend: offer` until someone chose.

**License.** LibreNMS is GPL version 3 or later
([their page](https://docs.librenms.org/Developing/Licensing/)), Sentinel is AGPL
version 3. Section 13 of both allows them in one program; the part that is theirs stays
under the GPL. So a profile that began as one of theirs keeps the comment that the tool
puts on top, and the header of their file, if it has one. Their copies of the makers'
MIB files are not covered by their license and never go into Sentinel. An OID by itself
is a fact that anyone may use. This is our reading, not legal advice.

No profile that ships today comes from there: each is written from the maker's own
documents. Use it for the next makers, and check each value all the same.

## Building on each other

A profile starts as a copy of the one it `extends`, without its `id`, `name`,
`about` and `match`. Then its own fields are put on top: field by field, lists
as a whole. `null` takes something away.

## Which profile a device gets

1. All profiles with a fitting `match`.
2. Without those that another of them builds on: a model beats its vendor.
3. Of what is left, the longest `object_id`, then the longest `description`,
   then people's own before ours.
4. None: `generic`.

## UPSes

`ups` is any UPS that knows the UPS-MIB (RFC 1628). Nothing in its number or its
text says that it is one, so the match is `answers`: before a profile is picked, a
device is asked for all of those in one message (`Library::asks`). `tripp-lite-ups`
and `eaton-ups` add what their own tables say of the battery. `apc-ups` reads
PowerNet-MIB instead, as older cards know nothing else. All use the same metrics
(`power_source`, `battery_charge`, `battery_minutes`, `ups_load`, ...), so rules and
pages need not know the maker.

On battery is CRITICAL: the power is out. The check then says how long it will last
(`health::more`). Levels: rule set `thresholds.ups`.

Tested with a recording of a Tripp Lite card. Eaton and APC are written from their
MIB files and have not met a real one yet.

## Printers

`printer` is any printer or copier with the Printer-MIB (RFC 3805); the match is
`answers`, on the first row of `prtGeneralTable`. Its two parts are read in
`devices/printer.rs`, as a file cannot describe them:

- `printer_state`: the bits of `hrPrinterDetectedErrorState` as one check. CRITICAL is
  what stops it from printing. "Toner is low" is left out when supplies have percents.
- `printer_supplies`: one value for each row of `prtMarkerSuppliesTable`, called by kind
  and color ("Black toner") and not by its description, which has the part number and
  sometimes a serial number: the check has to stay when a cartridge is replaced. Without
  a number the state is a word: some left, empty. For waste boxes the MIB counts the
  room that is left, so less is worse everywhere.

Brother says "some left" in the standard table. `brother-printer` reads the percents
from Brother's own list (`brInfoMaintenance`), whose layout is known from people who
worked it out, not from Brother. When a printer does not have it, the standard table is
used.

CPU, memory and storage are taken away: printers fill their memory on purpose. Levels:
rule set `thresholds.printer`. Written from the MIBs and tested with made-up printers.

A fact or an `answers` may be the first row of a table (ends in `.1`), as a printer is
device 1 of itself.

## Switches

`broadcom-switch` is any switch below Broadcom's own number (1.3.6.1.4.1.4413):
its FASTPATH software keeps CPU, memory, temperature, fans and power supplies in
the same tables for every maker. `edgeswitch` and `unifi-switch` build on it. The
state of the temperature is the device's own judgment, as what is too hot differs
by model; the degrees are a graph.

Written from the MIB files and not read from a real one yet. Makers that moved
these tables below their own number (Dell, Netgear) use other numbers for some
states, so do not reuse the profile for them unchecked.

## UniFi consoles and gateways

They run Linux with Net-SNMP. HOST-RESOURCES-MIB and ENTITY-SENSOR-MIB are not there,
so `unifi-console` reads UCD-SNMP-MIB:

- **CPU** is 100 less `ssCpuIdle`, the average of a minute.
- **Memory** is what is left by `memSysAvail`, which counts the file cache as free.
  Older versions of Net-SNMP do not know it; then there is no memory.
- **Temperatures and fans** come from LM-SENSORS-MIB in thousandths. A driver lists
  places for sensors that are not on the board: temperatures of exactly 0 and the
  fans without a name of their own (`fan1` to `fan4`) are left out. A named fan that
  stands still stays, with 0 rpm, since the one for the disk may stop.

Compared with a Dream Machine SE (UniFi OS 6).

## Cisco

`cisco` holds what IOS, IOS XE and NX-OS have in common: CPU, sensors and stacks.
It fits by the maker's number and one of those names in the description; other
Cisco devices (small business switches, phones) get `generic`. Cisco's MIB files
may not be shipped, so all numbers are written out, taken from version 1 and
Cisco's published MIBs.

- **IOS and IOS XE:** memory of the "Processor" pool, and on IOS XE that of the whole
  system. Temperature, fans and power supplies come from CISCO-ENVMON-MIB, where
  the switch judges them itself. Many models write the state into the name
  ("SW#1, Sensor#1, GREEN"); it is cut out, or a warm switch would lose its sensor
  and gain another. Some models say "normal" for a power supply without power.
- **NX-OS:** fans and power from CISCO-ENTITY-FRU-CONTROL-MIB. An empty place says
  `offEnvOther` and is not offered. A supply that is pulled out later says the same:
  then it is gone, and "SNMP answers" says so.
- **Pairs (VSS)** of Catalyst 4500 and 6500, from `CISCO-VIRTUAL-SWITCH-MIB`: one check
  for each switch of the pair, critical when it is not listed any more, one for the link
  between the two, and one for how many of that link's ports work. Only while the switch
  says that it is part of a pair (`cvsSwitchMode`). What a real pair
  lists after it lost a member was never seen.
- **Stacks:** the state of each member, and the stack cables as one check. Both only
  when there are two switches or more.

## Fortinet

`fortigate` is for every FortiGate, small or large: what a model lacks (a disk,
sensors) it does not answer, and then it is not offered. Its hardware sensors make
one check together, as a rack model has dozens. FortiOS starts to protect itself
when 88 % of the memory is in use (conserve mode), so that is where CRITICAL
begins.

A pair answers as one device, through the address of the unit in charge. Each
member then has a check for whether its configuration is the same as the
other's. A member that is lost is gone from the list, and "SNMP answers" says so.
Alone, a FortiGate has none of this.

SD-WAN has a row for each health check and line (`fgVWLHealthCheckLinkTable`): alive or dead,
latency and packet loss. A line can be dead behind a port that is up, so this is recommended.
A line without a health check is not in the table.

Tunnels are offered and not recommended: many only come up when something uses
them ([vpn-tunnels.md](vpn-tunnels.md)).

`fortiswitch` is for a FortiSwitch on its own and for one that a FortiGate manages:
both are asked themselves. It gives CPU, memory and disk. Its MIB has
temperatures, fans and power supplies only as traps, so those wait for phase 7.

Both are written from Fortinet's documentation and not read from a real one yet.

## HP and Aruba

`hp-switch` is for ArubaOS-Switch, which was ProVision on ProCurve switches: CPU,
memory, temperature, and the health of fans and power supplies as the switch judges
it. `aruba-cx` is for AOS-CX, which has other tables for the same. An empty place
for a power supply is not offered.

Written from HP's published MIBs and not read from a real one yet. HP switches with
Comware (numbers below 1.3.6.1.4.1.25506) get `generic`.

## People's own

Code: `crate::devices::profiles`, `api/device_profiles.rs`,
`sentinel_store::device_profiles` (migration 0075). A row is the file as it was
given, with its comments.

- There is **one library for the whole program** (`profiles::current`). Saving or
  deleting puts a new one in its place and raises `profiles::generation`; the
  collector then forgets what it worked out from the old one and looks at each
  device again at its next poll.
- **One that does not work never takes others down.** `Library::with_own` leaves it
  out, with those that build on it, and the list says why (`problem`). It can happen
  with an update of Sentinel: a new profile that ships can have the same id.
- **Saving** refuses a file with a mistake, the id of one that ships, and a change
  that would break another own profile. The id in the path has to be the one in the
  file.
- **Hidden**: saved, but no device gets it by itself. It can be tried on a host.
- `POST /device-profiles/preview` says what a file reads and which hosts would get it.
  Hosts are picked by what was read of them last. What a device `answers` is not
  kept, so `more_possible` says when others could follow.
- `POST /device-profiles/test` reads a host's device as a profile says and keeps
  nothing. It uses the credential that the device accepted last, and only if it may
  be used there.
- Everyone who is signed in can read them, changing takes *Manage settings*. A file
  is limited like those that ship: it can only read.

Export is the `source` of `GET /device-profiles/{id}`.

The page is `web/src/pages/DeviceProfiles.tsx` with `web/src/profiles/`. The editor
shows the preview beside the file, half a second after the last key; new, copy and
import are the same dialog with another text to start from. A copy is the text of
the file with another `id` and `name` (`copyOf`), so comments stay.

## Changing the format

`format` is 1. A new optional field keeps it. Anything an older Sentinel would
read wrongly makes it 2, and `Library::new` then has to read both. The agent
(phase 5) uses the same files: a check gets another way to be read next to
`snmp`, and `match` another field.

Limits: 64 KB a file, 200 checks, 6 levels, and the YAML reader's own budget
against files that unfold into millions of values.
