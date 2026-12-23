# Add something to monitor

**Configure > Add host** (or **Add host** on the Hosts page) starts with one
question: **What do you want to monitor?** Choose an answer and you get a
short form for just that. Everything you add becomes a **host** in the Hosts
list, and what Sentinel checks about it are its **services**.

| Choose | For | You type |
| --- | --- | --- |
| Device on the network | A switch, server, printer, camera: anything with an address | Its address, then pick the checks |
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
show how their services are, such as **OK** or **WARN**. Their page offers
only what fits; see [A host's page](host-page.md#quick-actions).

For a job, saving shows the address the job must call, **once**. Copy it.

## A device

- **Address or DNS name:** such as `10.20.0.2` or `core-sw-01.example.org`.
- **Name:** how it shows everywhere. For a DNS name, Sentinel proposes its
  first part.
- **It is up when:** it answers a ping (right for most devices), a port
  answers (for devices that block ping), or no host check at all.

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

- **Folder:** the host takes its settings from here, such as how often to
  check. See [Folders and sites](folders-and-sites.md).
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
