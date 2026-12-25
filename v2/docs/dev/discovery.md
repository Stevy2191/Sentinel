# Finding devices (developer notes, P4-E)

A scan looks at ranges of addresses and puts what it finds in an inbox. The rules
that everything here follows:

- **A scan reaches only the ranges it was given.** `discovery::ranges` turns what
  people typed into addresses, and nothing else decides where a packet goes. An
  address that a device reports (its other addresses, a neighbor, a redirect of
  its web page) is never followed out of them.
- **A scan does not hand out passwords.** A credential goes only to an address
  that answered, only if it was chosen for the scan, and only if its places cover
  the folder the device would be in. SNMPv3 goes first.
- **Discovery proposes, a person accepts.** Nothing found is monitored by itself.
- **What a device says is shown as a fact, and nothing is guessed.** No open port
  makes something a server.

## Tables (migration 0140)

| Table | What |
| --- | --- |
| `detection_policies` | What to look for, and what of that to watch. Three come with Sentinel and can be changed like others |
| `scans` | Ranges, exclusions, credentials, policy, folder, rate and schedule |
| `scan_runs` | Each run, with its plan as it was at the start and how far it is. Kept 90 days |
| `found_devices` | One row per device that is no host. Gone 30 days after it was last seen; an ignored one after a year |

## Ranges

`10.20.0.0/24`, `10.20.0.5`, `10.20.0.5-10.20.0.90` or `10.20.0.5-90`, 65,536
addresses at most in one scan. Refused: IPv6, loopback, `169.254.0.0/16` (cloud
servers keep secrets there), multicast. Addresses of the internet need a "these are
mine" (`own_public`), because a typo there scans a stranger.

## A run

`discovery::spawn` looks every ten seconds, or at once when someone presses Start
(`wake`). Runs go one after the other, in blocks of 256 addresses:

1. Addresses that hosts have are skipped and counted.
2. `Eyes::alive`: two pings, and then a TCP connection to HTTPS, SSH and Remote
   Desktop, as far as the policy looks for them. Only an accepted connection
   counts: a firewall can refuse for addresses that nobody has.
3. `Eyes::look`, 16 at a time: names (DNS only when the name leads back to the
   address, and NetBIOS), SNMP with phase 3's `devices::look`, then each port of
   the policy, with the greeting of SSH and the title of a web page.
4. `Scanner::keep`: everything of a block and the new position in one transaction.
   So a server that stops goes on at the last block, without finding anything twice.

`rate` limits the pings and connections. What follows on a device that answered is
not counted, so a scan of a full network sends somewhat more.

Someone who stops a scan stops it within two seconds; the block at hand is dropped.
A scheduled run that is more than an hour late waits for its next turn, because at
night is not in the morning. Times are in the time zone of All hosts.

## One device, one proposal

`discovery::same`, without a database, so read its tests first. In this order: the
serial number, the LLDP chassis id, an address that one of them says it has, then the
MAC address or the scanned address. Two known serial numbers or MAC addresses that
differ are always two devices. Two devices that merely list the same extra address
are two as well: every server with containers has `172.17.0.1`.

When it is not sure, there are two proposals. One too many is a nuisance; one too few
is a device that nobody ever sees.

MAC addresses come from the ARP tables of routers (`arp_stays`), not from a scan.
One with more than four addresses is a router that answers for others and does not
count.

## Checks of a found device

They are ready in `found_devices.checks` when it is found, as `{name, kind, params}`:
ping when it answered to one, then what the policy watches. Over SNMP those are the
offers with "watch". A page gets a web check only when it answers with 200 to 399,
otherwise its port is checked; without a certificate that Sentinel trusts for that
name, `tls_verify` is off. A page on port 80 that only leads to HTTPS gets no check of
its own when HTTPS has one.

## Tests

`tests/discovery.rs` runs scans on a made-up network (`probe::Made`): each port of
an address leads to something on this machine, and nothing is sent to a real network.
Use it for everything that scans.
