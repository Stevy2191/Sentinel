# Hosts

A **host** is anything Sentinel watches: a switch, router, firewall, UPS,
server, virtual machine, or a website or outside service. All of them work
the same way, and every host lives in a folder (see
[Folders and sites](folders-and-sites.md)).

## Adding a host

**Add host** on the Hosts page asks what you want to monitor and shows a form
for that: see [Add something to monitor](add-a-device.md). A host has these fields. Give
it a **name** (unique; capitals do not count) and a **folder**, then
how to reach it:

- **Type:** what it is, such as a device, a website or a domain name. Its
  page shows what fits that.
- **Address:** the main IP address, such as `10.20.1.2`.
- **More addresses:** other interfaces or IPv6 addresses, up to 32.
- **DNS name:** such as `core-sw-01.example.org`.

## Is it up? (check mode)

| Check mode | Use it for |
| --- | --- |
| **Ping** (default) | Most devices |
| **Agent heartbeat** | Servers running the Sentinel agent |
| **TCP port** | Devices that block ping; give the port, such as 443 |
| **None** | Hosts that only hold services, such as a website |

Ping and TCP checks use the address, or the DNS name if you choose
**Check the DNS name** (the default when a host has only a DNS name).

Changing the host check to **None** closes the problems that came from it
("Host check removed") and clears its last result. The history stays.

## Notes and links

**Notes** are Markdown: headings, lists, tables, links. Anything that
looks like HTML is shown as typed. **Links** (up to 20) go to the
vendor's portal, a runbook or another tool's page; they must start with
`https://` or `http://`.

## Enable, disable, pause

- **Disable** stops all checks. Use it for hosts that are switched off
  for a long time.
- **Pause** keeps watching quiet: the host's problems are closed, no
  alerts go out, and paused time does not count against availability.
  Use it during maintenance and add a note saying why. The host page lists
  past paused periods.
- **Enable** brings it back.

## Moving and settings

**Move** puts a host in another folder; it then takes that folder's
settings. To change one setting for one host only, override it on the
host's **Settings** tab: the tab shows each value and whether it is set on
the host, inherited from a folder, or the global default. Remove the
override to inherit again.

To change many hosts at once, or to add a host like one you already
have, see [Bulk edit and Clone host](bulk-edit-and-clone.md).

Every change is recorded in the audit log.
