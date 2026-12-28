# Folders and sites

**Configure > Folders and sites** holds the tree every host lives in. At
the top is **All hosts**; below it you make folders, as deep as you like,
for example `HQ / Server room / Rack A`.

The tree is on the left; the number after each folder counts the hosts in
it and below it. Choose a folder to see what it gives its hosts, and
**See its hosts** to open them in the Hosts list. **+ Folder** and
**+ Site** add one, inside the folder you are looking at unless you pick
another.

## Sites

A **site** is a folder that stands for a place: HQ, Annex, a data center.
Choose **+ Site** (or **Edit** a folder and check **This is a site**) and
fill in what you know:

- **Address**, and **latitude** and **longitude**, for the [map of the sites](maps.md).
  Choose **Search** beside the address, then the right place in the list: it fills in
  all three. See [Search for an address](maps.md#search-for-an-address).
- **Networks** at the site, such as `10.20.0.0/16`. Writing an address
  inside a network (`10.20.1.7/24`) is fine; Sentinel keeps the network
  (`10.20.1.0/24`).
- **Notes**, in Markdown (under Advanced).
- **Time zone**, as the site's `Time zone` setting (below).

A site cannot be inside another site, so each folder belongs to at most one
site. People can be limited to sites (see
[Users, roles and sites](users-and-roles.md)).

## Settings that flow down

Settings set on a folder apply to every host inside it, including in
subfolders, unless a nearer folder, a
[rule](thresholds-and-settings.md) or the host itself sets them too. The folder page shows each setting's value and where it
comes from: **set here**, **inherited from** a folder above, or **global
default**. Choose **Change** beside a setting to set it here, and **Use the
inherited value** in the same place to let it inherit again.

| Setting | Key | Default |
| --- | --- | --- |
| Check every | `check.interval_seconds` | 60 seconds (10 seconds to 1 day) |
| Check again after | `check.retry_interval_seconds` | 60 seconds (10 seconds to 1 day) |
| Tries before it is a problem | `check.max_attempts` | 3 (1 to 10) |
| Agent reports every | `agent.report_interval_seconds` | 30 seconds (10 seconds to 1 hour) |
| Time zone | `time_zone` | UTC; a name such as `America/Chicago` |
| Device web page | `web.link` | `https://{address}`; see below |
| Runbook | `help.runbook` | None; one of [your own articles](your-own-articles.md) |
| SNMP credentials | `snmp.credentials` | None; up to 5 [credentials](credentials.md), tried in order |
| SNMP port | `snmp.port` | 161 |
| SSH credentials | `ssh.credentials` | None; up to 5 [credentials](ssh-sign-in.md), tried in order |
| SSH port | `ssh.port` | 22 |
| Old SSH encryption | `ssh.old_encryption` | Not allowed; see [old switches](ssh-sign-in.md) |
| Configuration backup | `config.backup` | On; see [Config backup](config-backup.md) |
| Configuration system | `config.system` | Found over SNMP |

### Tags

The last row holds the folder's [tags](tags-and-labels.md), such as
*Environment: production*. Hosts inside get them the same way: the nearest
folder with a tag in a group wins, and a tag set on the host wins over
every folder.

### Device web page

Many switches, firewalls and UPSes have their own web page. Sentinel shows
a host's address as a link to it; clicking it opens the page in a **new
browser tab, straight from your computer to the device**. Sentinel does
not sit in between, so it adds nothing to attack, and the device asks for
its own login.

`web.link` says what the link looks like. It must start with `http://` or
`https://` and can use `{address}` (the host's address; IPv6 in brackets)
and `{dns_name}` (its DNS name, or the address when it has none), for
example `http://{address}:8080/admin`. Leave it empty for no link, for
example on a folder of servers without one. Set it once on a folder, with
a [rule](thresholds-and-settings.md) for many hosts, or on one host.

The full order, first match wins: **host > rule > folder (nearest first) >
device profile > global default**.

## Moving and deleting

- **Move** takes a folder with everything inside it. A folder cannot go
  into itself or one of its own subfolders, and a site cannot end up
  inside another site.
- **Delete** works only on an empty folder (no folders and no hosts). **All hosts** is never moved
  or deleted.
- Folder names are unique within the same parent (capitals do not count),
  and cannot contain `/`.

Changing folders takes **Edit inventory** everywhere, not only on some host
groups. Every change is recorded in the audit log with what it was before and
after.
