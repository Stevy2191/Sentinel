# Folders and sites

**Configure > Folders and sites** holds the tree every host lives in. At
the top is **All hosts**; below it you make folders, as deep as you like,
for example `HQ / Server room / Rack A`.

The tree is on the left; the number after each folder counts the hosts in
it and below it. Choose a folder to see what it gives its hosts, and
**See its hosts** to open them in the Hosts list. **+ Folder** and
**+ Site** add one, inside the folder you are looking at unless you pick
another. The tree and every menu with folders are in alphabetical order, so a
new one goes to its place by itself.

Wherever you choose a folder, for a new host for example, you first pick the
**Site** and then a **Folder** at that site. **Directly in** the site means in none of its
folders. A site without folders has no second menu. **No site** holds **All hosts** and
the folders outside every site. While you have no sites, there is one menu
with all folders.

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
| Tell when it runs at another site | `site.tell_moved` | Servers only; see [When a server runs at another site](running-at-another-site.md) |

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
- **Delete** takes a folder or site with the folders inside it, after a list of what goes along.
  See [below](#delete-a-site-with-its-folders). **All hosts** is never moved or deleted.
- Folder names are unique within the same parent (capitals do not count),
  and cannot contain `/`.

### Delete a site with its folders

1. Choose the site (or folder), then **Delete**.
2. Read what goes along: the folders inside it, and any circuits, agent install tokens and
   Discovery scans or rules that point there. Their settings, tags and notes are deleted too.
3. Choose **Delete site and … folders**.

Hosts are never deleted this way. When something still needs one of the folders, Sentinel says
**cannot be deleted yet** and lists all of it, with a link to where you change it:

- **Hosts inside**: move them to another folder or delete them.
- **Someone's access is limited to it**, also through a group or an open invitation: change that
  first, so nobody ends up seeing more than before.
- A **credential**, **host group**, **rule** or **alert action** uses it.
- A **redundancy group** belongs to it, as that has a check of its own.

Outages of hosts that were deleted earlier are kept, with the folder above.
[AI assistants](ai-assistants.md) cannot delete folders or sites.

Changing folders takes **Edit inventory** everywhere, not only on some host
groups. Every change is recorded in the audit log with what it was before and
after.
