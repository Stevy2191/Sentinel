# Add something to monitor

Open **Monitor > Hosts** and choose **Add host**. It starts with one
question: **What do you want to monitor?** Choose an answer and you get a
short form for just that. Everything you add becomes a **host** in the Hosts
list, and what Sentinel checks about it are its **services**.

| Choose | For | You type |
| --- | --- | --- |
| Server | A Linux or Windows server: CPU, memory, disks and more, from a small program on it | One command, on the server |
| Network device | A switch, router, firewall or access point, read over SNMP | Its address, then pick what to watch |
| UPS | A battery backup with a network card, read over SNMP | The same |
| Printer | A printer or copier, read over SNMP | The same |
| Device on the network | A NAS, camera, phone, a server without the agent: anything else with an address | Its address, then pick the checks |
| Website | A page loads, in time and with the right content | Its web address |
| Domain name | Its registration is about to run out | The domain |
| Certificate | A TLS (SSL) certificate is about to end or is not valid | Where it is |
| Port | A program, such as mail or a database, answers | An address and the port |
| DNS record | A name still leads to the right address or value | The name |
| Backup or scheduled job | A job did not report in on time | A name for the job |

Is it on something Sentinel already watches, such as one more port on a
server? Open that host and use **Add service** instead: see
[The host page](host-page.md).

**Monitor something else** goes back to the question.

To add many at once, use [a list](add-several.md) or
[scan your subnets](discovery.md).

## A server

1. Choose the **site** and **folder** it goes in, and whether you add one server or several.
2. **Show the command** shows one line. Copy it and run it
   on the server. See [Install the agent](install-the-agent.md) for what it needs.
3. The page waits, and says when the server has arrived. Its name, address and checks
   come from the server itself.
4. Check what to watch. What fits the server is checked already; more is under **More**.
   **Save** opens the host.

You can leave the page after step 2: the server is added with the checks that fit it.

The command works for 24 hours, for one server or for up to 50. An agent that comes too
late waits under **Hosts > Agents**; see [Agents](agents.md).

## A network device, UPS or printer

These are read over SNMP, a way for devices to tell how they are. Sentinel
only reads; it never changes anything on them.

**First, on the device:** turn on SNMP, on its own web page or command line.
Choose version 3 with a user and two passwords when it has that, or else
version 2c with a community that is not `public`. If it has a list of
addresses that may ask, add the Sentinel server.

**Then, in Sentinel:**

1. Type its **address** and choose the **site** and **folder** it goes in.
2. The first time, **Add a credential** with what you set on the device. It is
   kept for all devices that share it. See [Credentials](credentials.md).
3. **Find out what it is.** Sentinel asks the device and shows its maker,
   model, version and serial number. The name fills itself in.
4. **Choose what to watch.** What most people want is checked. The line under
   each shows how it is right now. **SNMP answers** always comes along: when
   the device goes quiet you get one problem, not one for each check.
5. **How it is connected.** For a network device, its neighbors show here too: say
   which one it is reached through and which are behind it, or leave it as Sentinel
   filled it in. See [Parents found for you](parents-found-for-you.md).
6. **Save.**

The state, traffic and errors of every port are kept without choosing them.
They show on the host's page under **Interfaces**, the traffic after about ten
minutes.

If it does not answer:

- Is SNMP turned on, and did you save that on the device?
- May this Sentinel server ask it? Look for an access list, and for a
  firewall between them (UDP port 161).
- Is the community or password right? Most devices say nothing at all when it
  is wrong.
- Does it use another port? Set **SNMP port** on the folder.

If it says **The device answers, but gives no data**, the community or user is
right, but the device lets it read nothing. This is set on the device:

- Look for the **view** of the community or user, such as `view` at the end of
  its `snmp-server community` line. It may be empty, or have the name of a view
  that does not exist.
- Compare with a device of the same kind that works, and make it the same. The
  view has to hold everything that Sentinel should read, most simply all of `1`
  (also called `iso`), read-only.

A device that gives only a part of its data is added as usual, with what it has.

**Save** asks the device by itself when you have not. If it does not answer,
you see why; press **Save** once more to add it anyway. It is then watched by
ping, and **Read over SNMP** on its page does the rest later.

You can still change the folder after the device was found. If its credential
may not be used in the new folder, Sentinel says so.

## A website, domain, certificate, port, DNS record or job

1. **Type what it is.** For a domain that is all: `example.org`, and
   **Save**. You can paste a link; Sentinel takes the part it needs.
2. **Name** fills itself in, and you can change it. It is how the host shows
   everywhere. The check gets a fitting name of its own.
3. **The settings** below are for this check only. Empty boxes show the
   value they take, so you can leave them.
4. **Also watch** offers checks that go well with it, such as the
   certificate of a website. **Add another check** has every kind. What is
   right for most is chosen already, so when in doubt leave them.

A domain needs no website or address record (A record) to be watched: its
end date comes from the registry. Leave **Web page**, **Certificate** and
**DNS name** unchecked for a domain that leads nowhere, or they will report
a problem.

Every setting is explained with its kind of check:
[Website checks](website-checks.md), [Domain expiry](domain-expiry.md),
[Certificate checks](certificate-checks.md),
[Ping and port checks](ping-and-port-checks.md),
[DNS checks](dns-checks.md) and [Push checks](push-checks.md) (for jobs).

A domain is not a device that is up or down, so in the Hosts list these
show how their services are, such as **OK** or **Warning**. Their page offers
only what fits; see [A host's page](host-page.md#check-now-and-tools).

For a job, saving shows the address the job must call, **once**. Copy it.

## A device

- **Address or DNS name:** such as `10.20.0.2` or `core-sw-01.example.org`.
- **Name:** how it shows everywhere. For a DNS name, Sentinel proposes its
  first part.
- **It is up when:** it answers a ping (right for most devices), a port
  answers (for devices that block ping), or no host check at all.

**Read it over SNMP** when it can, such as a NAS, or a printer that you came to from
[Find a device](find-a-device.md): choose the credential, or leave it at the one that works,
and press **Find out what it is**. When it says that it is a printer, switch or UPS, it is
added as one, with the same choices as [there](#a-network-device-ups-or-printer). If you
leave this alone, or it does not answer, the device is watched without SNMP.

Then pick what to watch. The recommended check is on already:

| Check | Tells you |
| --- | --- |
| Ping speed and loss | It is slow or loses packets, before it is down |
| Web page | Its own page at `https://<address>/` loads |
| Certificate | Its certificate is invalid or about to end |
| SSH, Remote Desktop | Port 22 or 3389 answers |
| DNS name | Its name still resolves (needs a DNS name) |
| Domain expiry | The domain registration is about to end (needs a DNS name) |

**Settings** beside a check opens its name, limits and options. **Add
another check** offers every kind, as often as you like, such as a second
port. All of them belong to this one device, and each has its own name so
you can tell which one failed.

Many devices make their own certificate, which no one else trusts. For
those, open the settings of **Web page**, then **Advanced**, and turn off
**Check its certificate**. For the **Certificate** check, turn off **It
must be trusted**: its end date is still watched.

You can add, change and remove checks later on
[the host's page](host-page.md).

## Where it goes

- **Site**, then the **Folder** at that site: the host takes its settings from
  here, such as how often to check. See [Folders and sites](folders-and-sites.md).
- **Tags:** leave them, and Sentinel fills in what it can. See
  [Tags and labels](tags-and-labels.md).

**On save** says what will start. **Save** opens the new host's page; the
first results show in about a minute. **Save and add another** keeps the
folder, tags and checks for the next one.

If something is wrong, nothing is added, and the page marks what to fix.

## One like you already have

Open the host it is like, then **More** and **Clone**. See
[Bulk edit and Clone host](bulk-edit-and-clone.md).

## Who can add hosts

People with the **Edit inventory** permission. If your role covers only
some folders or host groups, the host must end up in one of them.
