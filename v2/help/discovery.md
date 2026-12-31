# Discovery

Sentinel can look through your subnets and find the devices in them. What it
finds waits in an inbox. **Nothing is monitored until you add it**, or until a
rule that you made adds it. A scan looks only at the ranges you give it.

**Configure > Discovery** has five tabs.

| Tab | What it shows |
| --- | --- |
| Inbox | Devices that a scan found and that are not hosts yet |
| Scans | Where Sentinel looks, when, and how the last run went |
| Added automatically | Hosts that your rules added in the last 90 days |
| Service changes | Hosts whose device has a new part or sensor, or lost one |
| Ignored | Devices you do not want to hear about again |

## Start a scan

1. Choose **Scan subnets**.
2. Type the **subnets and ranges**, such as `10.20.50.0/24` or
   `10.20.51.10-10.20.51.200`. Under **Except**, type what to leave alone. One
   scan can have up to 65,536 addresses.
3. Check the **credentials to try**. Without one, devices are not asked over
   SNMP, and Sentinel can say much less about them.
4. Choose a **detection policy**: what to look for (see below).
5. Choose **Save and start**, or set **Run** to every day, every week or every
   few hours.

Scan only networks that are yours. For addresses of the internet, Sentinel
asks you to confirm that. A firewall or an intrusion detection system may
report a scan, so tell whoever looks after it.

You can stop a scan at any time. After a restart of Sentinel it goes on where it
was.

### What happens to your credentials

A credential is sent only to addresses that answer, only if you checked it for
the scan, and only where the [credential](credentials.md) may be used. SNMP
version 3 is tried first, because it does not send its passwords. Versions 1 and
2c send their community in readable form, so check those only for ranges where
you trust every device.

### From neighbor to neighbor

Under **Advanced**, **How** has a second way to look: Sentinel starts with what
your devices know about their neighbors (LLDP, CDP and ARP) and goes on from
there. It is much faster in a large range, but it misses devices that nobody
has talked to lately. It too stays within the ranges.

## Add what was found

Each device in the inbox shows its address, its name, what it says it is, and
what Sentinel will monitor.

The devices are listed under the scan that saw them last. To get through a long
list:

- Choose a **Scan**, a **Folder** or a **Type** above the list, or type a part of
  an address, a name or a maker. **Select all** then takes only what is shown.
- Click a heading to sort by it, and again to turn the order around.
- **Group by** puts the devices under their folder or type instead.
- In **Scans**, the **Inbox** column says how many devices of each scan still
  wait. Click the number to see only those.

A device that is a host already is not in the inbox. **Last run** in **Scans**
says how many of those the scan saw, as "known".

With the devices you want:

- Check one or more and choose **Add hosts**. A form opens with everything a
  host needs (see below). Nothing is added until you choose **Add** there.
- **Review** opens the same form for one device, with what it says of itself.
- **Remove from list** clears devices from the inbox, for example to see better
  what the next scan finds. A later scan shows them again if they are still
  there. To clear the whole inbox, check one, choose **Select all**, then
  **Remove from list**.
- **Ignore** takes devices out of the inbox, with a reason if you like. Later
  scans do not propose them again. To undo it, open **Ignored** and choose
  **Do not ignore**.

### Set the options of the new hosts

The form is filled in already, so you can also add the devices as they are.

- **Name**, **Folder** (first its site) and **Type** of each. **Site for all**,
  **Folder for all** and **Type for all** set every row at once; correct single rows after that. **✕** leaves a
  device out.
- **Tags**, such as the role. **Folder or automatic** fills them in as for every
  new host, see [Tags and labels](tags-and-labels.md).
- **Settings**. A host takes them from its folder. To set one on the new hosts
  themselves, choose **Add a setting**, for example **Check every** or **SSH
  credentials**.
- **Labels and place in the network**: labels, and the hosts these are reached
  through, so that one outage gives one alert.
- **Will monitor**: uncheck what you do not want. For several devices, one choice
  counts for all that have it.

Tags, settings, labels and **Reached through** are the same for all devices in the
form. Add devices that need others separately. If a device cannot be added, for
example because its name is taken, it stays in the form and says why.

A device goes into the site whose networks have its address (see
[Folders and sites](folders-and-sites.md)). If there is none, it goes into the
folder that is set for the scan.

A device with many addresses, such as a router, is listed once. A device that
no scan has seen for 30 days leaves the inbox by itself.

## Add devices automatically

Choose **Add automatically** to make a rule. Without one, everything waits for
you.

1. Give the rule a name.
2. Say which devices it is for: the **ranges** their address is in, a part of
   the **maker's** name, or what their **name looks like**, with `*` for
   anything. A device must fit everything you fill in. **Try on the inbox** shows
   what fits now, and adds nothing.
3. Choose the **site** and **folder**, or leave it to the site of their address.
4. Set how many hosts it may add **in 24 hours**. The others wait in the inbox.

When a scan is done, the rules that are on add what it found, with the checks
that the inbox shows. If a device fits several rules, the first one by name
counts. **Email me what it added** sends you a list after each scan that added
something.

Some devices stay in the inbox although a rule fits. The reason is shown
there: the limit was reached, another host has the name, or someone deleted the
host that was added before. Devices that you ignored are never added.

A device can say any name and maker it likes. Where strangers can plug
something in, use ranges too, and keep the limit low. For the same reason, a host that a
rule added gets no SSH password until you make its first
[configuration backup](config-backup.md) by hand.

## Find certificates

Check **Also look for certificates** in a scan. It then asks each address that
answers, and your hosts in these ranges too, for a TLS certificate on ports 443,
636, 8443 and 9443. **Certificates** lists what it found, with the one that ends
first on top. A weak key is marked: point at it to see why.

To hear about a certificate before it ends, select it and choose **Watch**. Its
host gets a check, see [Certificate checks](certificate-checks.md). If the
certificate is not trusted, for example because the device signed it itself, the
check only watches the end date. What is not a host yet must be added first.

Very old devices that only speak TLS 1.0 or 1.1 are not listed. A
certificate that no scan has seen for 30 days leaves the list.

## Detection policies

A policy says which services a scan looks for, and which of those get a check.
Three come with Sentinel: **Office**, **Servers** and **Network devices**.
Choose **Detection policies** to change them or to make your own. A policy that
a scan uses cannot be deleted.

## Who can use it

You need the **Edit hosts** permission. People who are limited to some sites see the
devices that would go there. Scans, rules and policies need the permission
for all sites.

You already have a list of your devices? See
[Add several hosts](add-several.md). For scripts: `/api/v2/discovery`, see
[the API](api.md).
