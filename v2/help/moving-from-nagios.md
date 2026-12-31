# Moving from Nagios

Sentinel can bring over the hosts, checks and groups of a Nagios server
(Nagios Core or Nagios XI). You see everything it would make first; nothing
changes until you choose **Import**. Nagios itself is not touched, and both
can run next to each other for as long as you like.

You need to be an Administrator.

## Get the file from Nagios

One file is enough: `objects.cache`. Nagios writes everything it watches
into it each time it starts. Copy it from the Nagios server to your
computer. It is usually one of:

- `/usr/local/nagios/var/objects.cache`
- `/var/cache/nagios4/objects.cache`
- `/var/cache/nagios/objects.cache`

If it is somewhere else, `object_cache_file` in `nagios.cfg` says where.

Two more files are worth adding:

- **`resource.cfg`**, if your checks use `$USER3$` and the like for
  passwords or addresses. A check that needs one that is missing is left
  out, and the page says so.
- The configuration files themselves (`hosts.cfg`, `services.cfg`,
  templates and so on) work too, all together, when you do not have
  `objects.cache`. Choose one or the other, not both.

These files can hold passwords. Sentinel reads them for this one import and
does not keep them.

## Look at it

Open **Monitor > Hosts > Add host** and choose **Import its hosts and checks**.
Then **Choose files**.

The page shows how many hosts and checks are:

- **New:** Sentinel makes them.
- **Already here:** a host with the same name is in Sentinel, or one host
  has the same address. It gets the checks it does not have yet, and stays
  as it is otherwise.
- **Later:** Sentinel cannot do these checks yet. See
  [What waits](#what-waits).
- **Left out:** the reason is next to it.

Then say how you want it. Each change shows at once what it does:

- **Put new hosts in** a site, and a folder there. To spread hosts over folders, open
  **Host groups** and pick a folder for a group. A host in more than one
  goes with the first, by name.
- **Hosts:** clear the box of a host to leave it out. Choose its name to
  see its checks.
- **Commands:** what each Nagios command becomes. Leave a command out, or
  make [push checks](push-checks.md) of what Sentinel cannot do itself.
- **People:** which account belongs to which contact. Sentinel finds them
  by email, then by sign-in name. It makes no accounts; add people first
  in **Admin > Users and roles**.
- **Keep how often Nagios checked each host:** off by default, so hosts
  follow [their folder](folders-and-sites.md).

## Import

Choose **Import**. It is all or nothing: if anything cannot be made,
nothing is. A few hundred hosts take up to a minute.

You can import the same files again later. What is here already stays, and
only what is new is added.

## What comes over

| In Nagios | In Sentinel |
| --- | --- |
| Host, with its address, notes and links | Host |
| How the host is checked | A ping, a port, or no check |
| `check_ping`, `check_icmp`, `check_fping` | Ping |
| `check_tcp`, `check_ssh`, `check_ftp`, and for mail `check_smtp`, `check_pop`, `check_imap` | Port |
| `check_http`, `check_curl` | Website |
| `check_http -C`, `check_ssl_cert` | Certificate |
| `check_dns`, `check_dig` | DNS |
| `check_domain`, `check_whois` | Domain |
| Parents, host dependencies | [What the host is reached through](one-outage-one-alert.md) |
| Service dependencies | What the service depends on |
| Host groups | [Host groups](host-groups.md) |
| Contact groups | [User groups](user-groups.md), of the people who have an account |
| Time periods | [Time periods](time-periods.md). `24x7` is **Always** |
| Notifications off on a host | Its alerts are off |

Limits for warning and critical come along where the check has the same
ones. When something differs, the check says so in the list.

`check_snmp` becomes [a single SNMP value](snmp-values.md). Its community or
user is not taken over: give the host, or its folder, an SNMP
[credential](credentials.md). A check that names its value, such as
`upsBatteryStatus.0`, needs that MIB file in Sentinel first. Nagios warns
*above* a limit and Sentinel *from* it, so `-w 70` becomes 71. Checks that
read several values at once are left out; add one for each.

## What waits

- **Other checks over SNMP**, such as those of switch ports, printers and
  UPSes: Sentinel finds these by itself. Give the host an SNMP credential
  and see [Add a network device](add-a-device.md).
- **Checks inside a server**, such as `check_nrpe`, NSClient, disk and
  processor load, and your own plugins, come with the server agent in a
  later version.
- **Passive checks**, where Nagios only waits for reports: pick **Push
  check instead** if you can change what sends them.

Import the same files again when a later version brings them.

**Alerts do not come over.** Set up [who is told what](alerts.md) in
**Alerting > Actions**. While both run, you can keep Sentinel's actions off
until you trust it.

## Side by side

While both run, see where they disagree. Open **Monitor > Hosts > Add host**,
**Import its hosts and checks**, then **Side by side**, and choose Nagios's
log:

- `nagios.log`, in the same folder as `objects.cache` or in
  `/var/log/nagios`.
- For the days before, the files in the `archives` folder beside it. Choose
  as many as you like, all at once.

The page lists every outage that only one of them found. Look at the ones
that lasted longest first:

| Only... | Often means |
| --- | --- |
| **Nagios** | Sentinel's limits are looser, or its check asks something else. Open the check and compare the settings |
| **Sentinel** | A short outage between two checks of Nagios, or limits that are tighter here |

- Only the final state counts, after all the retries. That is when Nagios
  tells people.
- Two outages are the same when they are at most 15 minutes apart.
- Only times both were watching count: from when the host was added to
  Sentinel, not while it was paused, and not while Nagios was stopped or a
  log file is missing. The page shows which times these are.
- **Only in Nagios** at the bottom lists what Sentinel does not check yet.
- If Sentinel itself was off for a while, Nagios finds more. See
  [System health](system-health.md).

A few weeks with nothing under **Only Nagios** that matters is a good moment
to turn on Sentinel's alerts and turn off Nagios's. The log is not kept, so
choose it again next time.

## The Nagios server itself

Nagios watches its own machine as `localhost`. In Sentinel that would be
Sentinel's machine, so it is left out. Add it with its real address.
