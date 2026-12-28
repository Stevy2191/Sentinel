# Sites

**Visualize > Sites** lists your places and how each one is. The state is that
of the worst host there; the colored marks say how the hosts of each
[role](tags-and-labels.md) are. Click a mark for those hosts.

**Map view** shows where they are; see [Maps](maps.md).

Sites are made under **Configure > Folders and sites**; see
[Folders and sites](folders-and-sites.md).

## The page of a site

Click a site for its internet lines, its open problems, its networks and your
notes. **Plan downtime** keeps the whole site quiet for a while, such as during
work on the power.

**Site map** shows the site's part of the [network map](network-map.md), when it
has network devices. Click it to open the full map.

## Internet and circuits

A **circuit** is an internet line, or a link to another site. Write down here
what you need when it is down: who to call, and which number they ask for.

1. Choose **+ Circuit**.
2. Give it a **Name**, and say if it is the primary or a backup.
3. If it goes to another site, choose that under **Leads to**. It then shows on the
   [map of the sites](network-map.md#several-sites-at-once). Write it down at one end only.
4. Choose the **Device** and the **Port** it is plugged in to. The list has the
   network devices, those of this site first.
5. Fill in the **Speed** you pay for, in Mb/s. Without it, Sentinel uses the
   speed of the port. A 200 Mb/s line on a 1 Gb/s port would then never look busy.
6. Fill in the provider, the circuit or account number, and the phone number.

| Column | What it says |
| --- | --- |
| State | That of the port. **Off**: someone turned the port off on the device. **Unknown**: no port was chosen, or its device does not answer |
| In, Out | What goes through now. In is toward the site when the port is on the site's own device |
| Load | The busier direction, compared with the speed |

A port can be up while the internet behind it is not. To be sure, also add a
[website check](website-checks.md) or a ping of an address on the internet.

To hear about a port that goes down, see [Ports](ports.md).

## Redundancy

Two lines that back each other up belong in a group, so that you hear when
nothing is left to fall back on. The card shows how each group is and what it
uses now. See [Links that back each other up](redundancy.md).

Changing circuits and groups takes **Edit inventory** everywhere. A site deleted takes its
circuits along; a device deleted only leaves them without a port.
