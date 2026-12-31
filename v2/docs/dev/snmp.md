# Reading devices over SNMP (developer notes, P3-B2)

`crates/sentinel-snmp` asks devices; nothing else in Sentinel talks to the
SNMP library (`async-snmp`, pinned, because every version before 1.0 may
change). Tests: `crates/sentinel-snmp/tests`, against
[simulated devices](simulated-devices.md).

## It only reads

The crate has no function that changes a device or sends anything on its own.
`tests/read_only.rs` fails when a write of the library is used here, or when
another crate depends on the library itself. Port actions, in a later phase,
will be a separate part with a separate sign-in.

## Use

```rust
let mut device = snmp.device(address, &login, Limits::default()).await?;
let values = device.get(&oids).await?;                 // what it has, by OID
let ports = device.table(&if_entry, &[2, 8]).await?;   // rows by index
```

`Snmp` is made once and is cheap to clone. Every poll has a socket, and so a source
port, of its own: see [Sockets](probes.md#sockets-do-not-outlive-a-check).
`Login` takes a few milliseconds to make for SNMPv3 (its keys are stretched
from the passwords): keep it. A `Device` is one poll. It holds the device's
only turn, so a second poll of the same address waits; drop it when done.

What it takes care of, so that no caller has to:

| Problem | What happens |
| --- | --- |
| A device refuses a whole message over one value (some UPS cards: `badValue` for their uptime) | Each value is asked for alone; those it has come back |
| A message is too big for it | Asked for in halves, then alone |
| It refuses to send many at once | The table is read one value after the other |
| It has no such value | It is not in the answer. That is never an error |
| It goes in circles, or a table never ends | The walk stops with `complete: false`. **What is missing then is not gone** |
| It says nothing | `retries` more tries, then the poll is over. Never one try per value: a dead device would hold up others |
| It is slow | `deadline` for the whole poll |

`Limits` has the numbers: 2 s for an answer, 1 retry, 30 s and 100,000 values
for a poll, 20 values in a message, 25 at once in a table.

`in_vlan` asks about one VLAN of a Cisco switch: a context with SNMPv3,
`community@vlan` before that.

## Errors

`SnmpError` says what to do about it, in words that people see. `answered()`
is whether the device is there at all: an error is an answer. `sign_in()` is
whether the credential is at fault.

- **A wrong community and a dead device look the same.** Devices ignore a
  community they do not know. The message names both.
- **An empty view looks like success.** A device whose view for the sign-in is
  empty or missing answers without an error, and has no value for anything
  (`noSuchObject`, `endOfMibView`; `noSuchName` with SNMPv1). When not even the
  system group says anything, `has_data` asks what comes first at all, below `1`
  and in the two usual places. Nothing there is `NoData`, a problem of the
  sign-in. One value anywhere, or an error, and the device is taken as it is: many
  have only a part.
- SNMPv3 says when the user or its password is wrong. It says nothing about a
  wrong privacy password. `hello` then asks as a user that does not exist: a
  device that turns that down is there, so the privacy password is wrong. A
  poll does not do this, as it costs one more timeout.

No error and no `Debug` output holds a community, a password or a key.

## Values

`Value` keeps the kind the device gave. Two counters need `counter()` to work
out a rate (`number()` loses digits beyond 2^53). `text()` is safe to store and
show: control characters are gone, and bytes that are not UTF-8 are read as
Latin-1. Text from a device is still untrusted: never put it into a page as
HTML, or into a command.
