# Network map

**Visualize > Network map** shows your routers, firewalls and switches and the
cables between them. Sentinel draws it by itself and keeps it up to date.

## What is on it

- Hosts with the role **core**, **distribution**, **access**, **router** or
  **firewall**, and hosts added as a network device. Set the role on the host's
  page, under **Tags**.
- Links come from LLDP and CDP, which devices use to say what they are connected
  to, and from the MAC tables of switches. Turn LLDP on where you can: without
  it, some links are missing or not certain.
- A port with the role **internet** is a link to the internet.
- Devices without any known link stand under **Not linked**.

Choose the map at the top: a site, or a folder with several sites. What is
connected to a site that is not on the map leads to one box, **Other sites**.

## Read it

| You see | It means |
| --- | --- |
| Green, amber or red line | Under 70%, 70 to 90%, or over 90% of its speed is used, in the busier direction |
| Red, dashed line | Down, or a device on it is down |
| Gray line | Nothing was read in the last 15 minutes |
| Dotted line with **?** | Not certain: worked out from MAC tables only |
| **2×10G** | Two cables of 10 Gb/s |
| **+ 6 more** | Devices in the same place, folded into one box. It turns red when one of them is down |

**Links: errors** colors the lines by errors per second instead.

## Get around

- Drag to move. Zoom with **+** and **−**, by pinching, or with the mouse wheel
  while you hold Ctrl (Cmd on a Mac). **Fit** shows everything again.
- From far away, a site is one box. Click it to go there.
- **Find on map** takes a name or the start of an address. Press Enter to go
  to the device, and again for the next one.
- Click a device to see its uplinks, what is behind it and its problems, and to
  ping it. Click a line to see its ports, traffic and errors. A line can stand
  for several cables.

## Choose what shows

Under **Map settings**, for you alone:

- **Show** adds access points and servers, or leaves out access switches. What
  is left out is counted on the switch it is connected to.
- **Collapse a group** says how many devices stand side by side before the rest
  is folded.
- **Device labels** shows addresses instead of what is on each device.

## Things stay where they are

A new device takes a free place, and nothing else moves. The place of one that
is gone stays free for a week. The map is the same for everyone.

**Tidy up** lays everything out again, for everyone. **Undo** brings the places
from before back. Both need permission to edit hosts, in every folder.

## Something is missing

- **A device:** check its role, and that its folder is part of the map.
- **A link:** open the device and look at **Neighbors**. If nothing is there,
  turn on LLDP on both devices, and check that Sentinel can read them over SNMP.

## Related

- [Ports](ports.md)
- [Tags and labels](tags-and-labels.md)
- [Folders and sites](folders-and-sites.md)
