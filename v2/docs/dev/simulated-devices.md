# Simulated devices

`crates/sentinel-simdevice` answers SNMP like a switch, a UPS card or a
radio, inside the test that needs it. No container, no fixed port.

```rust
let device = Device::from_text(include_str!("../devices/edgeswitch.snmprec"))?;
let served = serve("127.0.0.1:0".parse()?, device.clone(), Access::community("public")).await?;
// poll served.addr, then change the device while it runs:
device.set("1.3.6.1.2.1.2.2.1.8.3", Cell::Fixed(Value::Integer(2)))?;
device.restart();
```

`Access` also takes SNMPv3 users. A device answers v1, v2c and v3 on the same
port and stops when `served` is dropped.

## Devices that misbehave

Real devices do odd things, so these can too (`Quirks`, or a comment line at
the top of the recording):

| Line | What it does |
| --- | --- |
| `# refuse 1.3.6.1.2.1.1.3.0 badValue` | a request that holds this value fails as a whole, as some UPS cards do |
| `# delay-ms 300` | answers late |
| `# only-v1 yes` | says nothing to v2c and v3 |
| `# max-values 10` | `tooBig` for larger requests |

In code there are also `silent`, `lose_every` and `loops_at` (a walk that
never ends).

`nonsense` makes devices and files that make no sense, each from a number:
`spoil` for values, `garble` for bytes. Whoever reads something new from outside adds
it to such a test ([threat-model.md](threat-model.md#j3-review-results-phase-3)).

## Recordings

One line per value, `OID|type|value`, the format of the Python `snmpsim`, so
recordings from version 1 work as they are. They live in
`crates/sentinel-simdevice/devices/`.

### Recording a real device

The repository is public. A recording is cleaned while it is made; the raw
answers are never written to disk.

```
export SNMP_COMMUNITY=...      # or SNMP_USER, SNMP_AUTH_PASSWORD, SNMP_PRIV_PASSWORD
cargo run -p sentinel-simdevice -- record 10.20.0.5 devices/new.snmprec
```

What happens to it (`scrub.rs`):

- Left out: SNMP users and communities, addresses and routes, connections,
  running programs, configuration copies.
- MAC and ARP tables stay, with a made-up address for each station (the same one
  in both tables and as a neighbor), since where a station is seen is what
  phase 4 works from. IPv6 rows are left out.
- A recording has only the device's own context. The MAC tables that a Cisco
  switch keeps for each VLAN are set in tests with `Device::context`.
- Replaced, the same original always by the same made-up value: names,
  locations, descriptions, serial numbers, MAC addresses (`02:00:00:...`), IP
  addresses (`10.20.x.x`).
- Text stays only in listed columns that name hardware and software
  (`KEEP_TEXT`), and is still searched for addresses, names and serials. For
  a vendor's own column, look at what is in it, then add `--keep OID`.

If something still looks private, no file is written. Read the file through
before you commit it anyway: a tool cannot know every name.

A test (`recordings_in_the_repo_hold_nothing_private`) checks every
`.snmprec` in the repository on each run. Check one by hand with
`cargo run -p sentinel-simdevice -- check FILE`.

## Trying it by hand

```
cargo run -p sentinel-simdevice -- serve 127.0.0.1:1161 crates/sentinel-simdevice/devices/*.snmprec
```

Each file gets the next address (127.0.0.1, 127.0.0.2, ...), community
`public`.

## Active Directory

`sentinel_simdevice::directory` is a pretend one over LDAPS: see
[active-directory.md](active-directory.md#trying-it).

## Over SSH

`sentinel_simdevice::ssh` is a command line to sign in to, with made-up
configurations: see [config-backup.md](config-backup.md#trying-it-without-a-device).
