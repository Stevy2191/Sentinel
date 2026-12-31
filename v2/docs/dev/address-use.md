# Address use

Task F7 of phase 4. Help: [address use](../../help/address-use.md).

| Part | Where |
| --- | --- |
| Tables | `interface_addresses`, `subnets`, `station_names.points_to` (migration 0152) |
| Addresses of routers | `roles::ways` reads them, `address_use::sync_own` keeps them |
| Where a name leads | `connections::station_names`, once a day |
| Reading | `sentinel_store::address_use` |
| Rules, without a database | `connections::address_use` |
| API | `/api/v2/address-use` (`api/address_use.rs`) |
| Pages | `web/src/pages/AddressUse.tsx`, `SubnetDetail.tsx`, `web/src/addresses/` |

| Request | What |
| --- | --- |
| `GET /address-use` | All subnets with their numbers; hidden ones are marked |
| `GET /address-use/look` | What needs a look, the worst first |
| `GET /address-use/subnet?network=10.20.50.0/24&part=10.20.50.0` | One subnet, and the addresses in use in one /24 of it |
| `PUT /address-use/subnet` | What a person says about it; everything is replaced |
| `DELETE /address-use/subnet?network=…` | Forgets that |

## Which subnets there are

Those of `ipAdEntAddr` with `ipAdEntNetMask` on devices that pass traffic on
(`ipForwarding`), read with the neighbors every five minutes. Left out are loopback and
link-local addresses, networks that are not private (a provider's), those smaller than a
/30, and bridges a server has for its containers (`port_poll::made_up`).

`subnets` holds only what a person said. A subnet is known by its network and nothing
else, so two sites with the same network are one row, and their numbers add up.

Name: the person's, or the description of the port, or its name. Site: the person's, or the
site with that network, or the site of the router. VLAN: the person's, or the one in the
name of the port (`Vlan50`, `lan1.50`), or the one that switches have at least four of five of
its devices in, and at least three. `vlan_from` says which. On a UniFi gateway (profile
`unifi-gateway`) the bridge `br50` is VLAN 50 as well, and `br0` is the default network
without a number (`vlan_of_bridge`). Other devices number their bridges as they like, so
nothing is read from them.

## Which addresses are in use

Read anew for each request: `arp_stays` (30 days), addresses of routers and hosts, and what
scans found in 30 days. The match with the subnets is done in Rust by prefix length (`Index`),
as the same join takes PostgreSQL much longer. An address counts in every subnet around it.

## Two devices on one address

`twice` looks at who had the address on one port of one router in the last day. A then B is
a new owner. A, B, A means that both have it. Two routers are never compared: their tables
keep an address for hours after it moved, and two sites can have the same network. Two ports
of one host do not count.

A router is read every five minutes, so two devices that take turns are found within some of
these, and not at once.

## Names that lead elsewhere

`elsewhere` lists addresses whose DNS name leads only to others. Left out are those where the
name leads to another address of the same host (`interface_addresses` and `hosts.address`):
a router has an address in every subnet, and often one name for all. Also left out, as
nobody could clean them up:

- a name that three or more addresses have that are no host's: "iphone", or what a maker
  calls all of its devices,
- a device with a made-up MAC address (the second digit is 2, 6, A or E): phones change it.
  Not `52:54:00`, which KVM gives its guests,
- a name that leads to 127.0.0.0/8, as Debian writes it into `/etc/hosts`,
- a device with two connections: the address that the name leads to is in use and has the
  same name. If the device there had this address before, it moved, and the entry is old.

## DHCP

No device tells which range is how full: `fgDhcpLeaseUsage` of a FortiGate is one percentage
for each DHCP server, by its virtual domain and its number in the configuration
(`config system dhcp server`, `edit 3`). Nothing over SNMP says which subnet that is. It is a
check of the profile, called by that number. For a subnet a person enters the range, and the addresses in use in it in the last
24 hours are counted, which comes close to the leases. The Windows DHCP server follows with
the agent (phase 5).

## Who sees what

Somebody who is limited to some sites sees the subnets of the routers and folders they may
see, and only what hosts there saw. Changing needs *Edit inventory* everywhere, like sites.

## Not here yet

- IPv6.
- `ipAddressTable`: devices that no longer have the old table show no subnets.
- **Scan now**: comes with the page for scans.
- Alerts: what needs a look opens no problem.
