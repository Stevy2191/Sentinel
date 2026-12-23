# Add a device

**Configure > Add device** (or **Add device** on the Hosts page) puts a
switch, server, website or anything else with an address under watch. Three
things are enough: an address, a name, and **Save device**.

## 1. Type its address

- **Address or DNS name:** such as `10.20.0.2` or `core-sw-01.example.org`.
  You can paste a link; Sentinel keeps the host in it.
- **Name:** how it shows everywhere. For a DNS name, Sentinel proposes its
  first part.
- **It is up when:** it answers a ping (right for most devices), a port
  answers (for devices that block ping), or no host check at all.

## 2. Pick what to watch

The recommended check is on already. Check the others you want:

| Check | Tells you |
| --- | --- |
| Ping speed and loss | It is slow or loses packets, before it is down |
| Web page | Its own page at `https://<address>/` loads |
| Certificate | Its certificate is invalid or about to end |
| SSH, Remote Desktop | Port 22 or 3389 answers |
| DNS name | Its name still resolves (needs a DNS name) |
| Domain expiry | The domain registration is about to end (needs a DNS name) |

**Settings** beside a check opens its limits and options. **Add another
check** offers every kind, as often as you like, such as a second port or a
[push check](push-checks.md) for a backup job.

Many devices make their own certificate, which no one else trusts. For
those, open the settings of **Web page**, then **Advanced**, and turn off
**Check its certificate**. For the **Certificate** check, turn off **It
must be trusted**: its end date is still watched.

You can add, change and remove checks later on
[the host's page](host-page.md).

## 3. Say where it goes

- **Folder:** the device takes its settings from here, such as how often to
  check. See [Folders and sites](folders-and-sites.md).
- **Tags:** leave them, and Sentinel fills in what it can. See
  [Tags and labels](tags-and-labels.md).

**On save** says what will start. **Save device** opens the new host's
page; the first results show in about a minute. **Save and add another**
keeps the folder, tags and checks for the next one.

If something is wrong, nothing is added, and the page marks what to fix.

## One like you already have

Open the host it is like, then **More** and **Clone**. See
[Bulk edit and Clone host](bulk-edit-and-clone.md).

## Who can add devices

People with the **Edit inventory** permission. If your role covers only
some folders or host groups, the device must end up in one of them.
