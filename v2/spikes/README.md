# Phase 0 protocol spikes

Question: can three young Rust crates carry Sentinel 2's network side?
Run date 2026-12-10, against `deploy/snmpsim` (Python snmpsim 1.2.2, 30
simulated devices on UDP 1161-1190) and hand-built flow packets.

```
cd v2
cargo run -p protocol-spikes --bin snmp            # needs the simulator running
cargo run -p protocol-spikes --bin mib
cargo run --release -p protocol-spikes --bin netflow
```

All three are MIT OR Apache-2.0 and need Rust 1.88 or newer, which the
workspace now requires. All are pre-1.0, so pin exact minor versions and
expect API changes on upgrades.

## async-snmp 0.19.1: go

| Check | Result |
| --- | --- |
| v2c GET sysName | `sim-edgeswitch` |
| GETBULK walk of ifTable | 728 varbinds in about 0.2 s |
| SNMPv3 authPriv (SHA-1 + AES-128) | works with the simulator's v3 user |
| Wrong community | clean error, no hang or panic |
| 30 devices walked at once | 10,920 varbinds, 0 failures, about 2.5 s (the Python simulator is the bottleneck) |

Notes for the build:
- A wrong community took 5 s although the request timeout was 0.5 s: the
  default retry policy multiplies it. Set retries explicitly per device
  profile so a dead device can't stall a poll cycle.
- Has trap/inform receiving, SHA-2 auth, AES-192/256 and a shared UDP
  transport, which phase 3 (traps) and the 25k-port scale target need.
- Not yet tried: agents that refuse a whole GET over one value (v1's
  `GetEach` workaround for Tripp Lite), and engine-ID discovery against
  real Cisco and FortiGate gear. Both belong in the phase 2 device tests.

## mib-rs 0.10.0: go

| Check | Result |
| --- | --- |
| Load the 18 IETF modules v1 ships (`backend/internal/mib/ietf`) | 40 ms, 20 minor diagnostics |
| Name to OID and back | `ifHCInOctets`, `ifOperStatus`, `sysUpTime`, `upsBatteryStatus`, `ifDescr.7` all round-trip |
| Uploaded MIB with a missing import | loads in the default permissive mode and still resolves the object |

Notes for the build:
- Permissive by default, which suits "upload a vendor MIB and go". The
  "Custom SNMP checks" upload preview should show the diagnostics list and
  offer strict mode in Advanced.
- Diagnostics carry module, severity and source range, enough for the
  preview to point at the bad line.
- Table index codecs (`IndexSchema`, `BoundIndexCodec`) cover the
  ifIndex/entPhysicalIndex decoding v1 does by hand.

## netflow_parser 1.0.6: go, with one setting

| Check | Result |
| --- | --- |
| NetFlow v5, 30 flows | decoded correctly |
| IPFIX template, then data | 20 of 20 records decoded |
| IPFIX data before its template | 0 records and **no error** (silently dropped) |
| 20,000 random packets | no panic, errors reported |
| Throughput on one core (release) | IPFIX about 8 million records/s; v5 far faster |

Notes for the build:
- Data that arrives before its template (exporter or Sentinel restart) is
  dropped silently by default. Turn on the parser's pending-flow cache and
  count drops per exporter on the Traffic health page.
- Keep one parser per exporter (template state is per source), and set the
  template-cache and field-count limits: flow packets are untrusted input.
- Throughput is far beyond the planned load, so one collector task is enough
  for phase 6.

## Skeleton sizes

Release builds of the phase 0 skeleton: `sentinel-server` 1.9 MB,
`sentinel-agent` 0.35 MB (stripped, thin LTO). The agent budget is about
10 MB.
