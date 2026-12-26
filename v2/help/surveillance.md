# Surveillance and TV mode

**Dashboards** shows how everything is at a glance: every site, your
servers, and the worst problems. It is made for a screen on the wall, and
updates by itself.

## Sites

One row per site, with a mark for each [category](tags-and-labels.md) of
host it has, such as Network, Power or Websites. **✕ Network 4 / 18** means
that 4 of the 18 hosts there need a look, and that the worst is critical.
**✓ Power 2** means that both are fine. Sites that need a look come first.

A host counts with everything on it: when one of its services is critical,
so is the host. What is in [downtime](downtime.md) does not count; a site
that is completely in downtime says until when.

Choose a mark to see its hosts.

## Servers

Hosts of the categories **Servers** and **Hypervisors**, by role.

## Active problems

The worst first. [Symptoms](one-outage-one-alert.md), suppressed problems
and those in downtime are left out.

## On a TV

Choose **TV mode**. The dashboard fills the screen without the menu, and
everything is larger on a larger screen. **Esc** leaves it.

To start a TV there directly, open `/tv` on your Sentinel address. Make an
account of its own for it with the **Viewer** role, limited to the sites
that the room may see ([Users and roles](users-and-roles.md)). It stays
signed in while TV mode is open.

A [network map](network-map.md) has a TV mode of its own.
