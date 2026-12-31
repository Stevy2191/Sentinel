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
- **Discovery proposes, a person accepts.** Nothing found is monitored by itself,
  except by a rule that someone made.
- **What a device says is shown as a fact, and nothing is guessed.** No open port
  makes something a server.

## Tables (migrations 0140 to 0143)

| Table | What |
| --- | --- |
| `detection_policies` | What to look for, and what of that to watch. Three come with Sentinel and can be changed like others |
| `scans` | Ranges, exclusions, credentials, policy, folder, rate and schedule |
| `scan_runs` | Each run, with its plan as it was at the start and how far it is. Kept 90 days |
| `found_devices` | One row per device that is no host. Gone 30 days after it was last seen; an ignored one after a year |
| `auto_add_rules` | Rules that add what is found (E5) |
| `auto_added` | What they added. Kept a year |
| `found_certificates` | The certificate that each port showed last (E8). Gone 30 days after it was last seen |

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
3. `Eyes::look`, 64 at a time: names (DNS only when the name leads back to the
   address, and NetBIOS), SNMP with phase 3's `devices::look`, then each port of
   the policy, with the greeting of SSH and the title of a web page.
4. `Scanner::keep`: everything of a block and the new position in one transaction.
   So a server that stops goes on at the last block, without finding anything twice.

`rate` limits the pings and connections. What follows on a device that answered is
not counted, so a scan of a full network sends somewhat more.

Someone who stops a scan stops it within two seconds; the block at hand is dropped.
A scheduled run that is more than an hour late waits for its next turn, because at
night is not in the morning. Times are in the time zone of All hosts.

### From neighbor to neighbor (E3)

A scan with `method = 'neighbors'` does not try every address. It starts with what
our devices know (`neighbors` and `arp_stays`), asks each new device that answers
over SNMP for its own LLDP, CDP and ARP tables, and goes on from there. Only addresses
in the ranges count, whoever told of them. For a /16 this takes minutes instead of
half an hour, but it misses what no device has talked to lately.

How many addresses there are grows on the way (`scan_runs.total`). Whom devices know
is not kept, so after a restart such a run begins anew (`store::anew`).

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

## The inbox (E4)

`api::found`, for everyone who may change hosts; people limited to some sites see
what would go there. Rows whose address a host has by now are left out. `store::host_addresses` says which these
are, for scans as well: what people entered, and the addresses of a router's own ports
(`interface_addresses`) while the port is up and no other host has the same one.

- **Add** makes each device a host in a transaction of its own, with the checks it was
  proposed for, and deletes its row. The tags, labels and settings (`BulkEdits::apply_in`)
  and the parents that someone chose in `AddFoundDialog` are in that transaction too, so
  no host is added without them. One that fails does not hold up the others.
  A device that only answers on a port gets a host check of that port. Its other
  addresses go along, except those that another device has too.
- **Remove** deletes the row (`store::forget`), so the next scan that sees the device
  proposes it as new. Ignored rows are left alone: without them the device would be
  proposed again.
- **Ignore** keeps the row with who, when and why. The next scan finds it and updates
  it, and it stays ignored; when two rows turn out to be one device, the ignored one
  wins. Deleting a host does not ignore it, so it is found again.

## Rules that add by themselves (E5)

`discovery::auto` runs when a run came to its end, not when someone stopped it: a
device with several addresses is one device only then. It looks at what this run saw.

- `Match` compares, and has no database. A rule that asks for nothing matches nothing.
  Rules go by name, and the first that matches a device decides.
- The limit counts the last 24 hours (`auto_added`), so nobody gets twice as many
  around midnight.
- What a rule could not add keeps the reason in `found_devices.not_added`. The next
  run tries again.
- A host that someone deletes would be found and added again every night. So an address
  that `auto_added` has without a host is left to people.
- A host that a rule added gets no SSH password by itself, see
  [config-backup.md](config-backup.md).
- Hosts are made with `Access::system()`, and the audit log names the rule. Making a rule
  needs the right to change hosts everywhere.
- The email goes to a user, and only to one who asked for it and may still see every
  site. It is sent once: when that fails, the log says so, and the tab has the same list.

## Certificates (E8)

A scan with `certificates` calls `Eyes::certificates` for each device it looked at,
and for the hosts in the block, which it otherwise skips. It never leaves the ranges, and
the connections are paced like all others.

- A host is asked for by its DNS name, anything else by the name DNS gave or its address,
  because one server can have several certificates.
- `cert::check` returns what it saw when the handshake breaks off after the certificate
  came, with the reason in `chain_error`. So weak keys, which rustls refuses, and servers
  that want a certificate of ours are read too. rustls has no TLS 1.0 and 1.1, so
  devices with nothing newer are missing.
- The host is not stored: it is the one with this address when the list is read. It is
  watched when it has a `tls` service for the port.
- `watch` makes that service with `Services::create`, like a person would. With a problem in
  the chain it sets `check_chain: false`, or the new check would be down at once.

## Add several (E6)

`/api/v2/hosts/several`, for everyone who may change hosts:

- `read` turns a pasted list or a CSV file into hosts (`crate::several`): one on
  each line, or columns in any order, known by their headings or, without
  headings, by whether the address is first. The CSV export of Hosts can be read
  back. It says where each goes and which are hosts already. A mistake is
  said beside its line, so one never hides the others.
- `look` runs the scanner's look (`Scanner::one`) at one address that a person typed.
  Someone who names an address wants to know, so SNMP is asked even when neither
  a ping nor a port answers, which a scan does not do. The web app calls it for four
  at a time, so it can show how far it is.
- `add` makes each host in a transaction of its own, up to 100 in a request.
  With `dry_run` the transaction is taken back: everything is checked by the
  code that saves it, and not by a second copy of the rules. The page always does
  this first for the whole list.

## Tests

`tests/discovery.rs` runs scans on a made-up network (`probe::Made`): each port of
an address leads to something on this machine, and nothing is sent to a real network.
Use it for everything that scans.
